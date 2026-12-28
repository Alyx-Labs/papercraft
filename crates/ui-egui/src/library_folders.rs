//! Library organization for the Notebooks home screen: the folder model, the
//! left navigation sidebar (Library views, folder tree, tags), subfolder tiles,
//! folder action menus, notebook drag-and-drop, and the notebook folder picker.
//!
//! Interaction model:
//! - Exactly one *place* is open at a time ([`LibraryScope`]): Library,
//!   Favorites, Unfiled, Trash, a folder, or a tag.
//! - Opening a folder shows its subfolders as tiles plus the notebooks stored
//!   directly inside it, like a file browser.
//! - Notebooks move by dragging them onto any folder (sidebar row or tile), or
//!   through the "Move to Folder" menu on every notebook.
//! - Folder actions (new subfolder, rename/move, delete) live in the `...` menu
//!   on each folder row, its right-click menu, and the open folder's header.

use egui::{
    Color32, CornerRadius, FontId, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2,
};
use papercraft_color::{
    Color, adjust_oklch_lightness_for_contrast, oklch_lightness, relative_luminance,
};
use papercraft_doc::{
    FOLDER_COLOR_PRESETS, MAX_FOLDER_DEPTH, MAX_FOLDER_PATH_CHARS, MAX_LIBRARY_FOLDERS,
    sanitize_library_folders,
};
use serde_json::json;

use crate::PaperCraftApp;
use crate::icons::{Icon, compact_icon_button, paint_icon, snap_icon_rect_to_pixels};
use crate::modal::{self, ActiveModal};
use crate::theme::{Tokens, to_color32};

/// Fixed width of the Library navigation sidebar (standardized with the Pages sidebar).
pub(crate) const SIDEBAR_WIDTH: f32 = crate::STANDARD_SIDEBAR_WIDTH;
/// Below this window width the sidebar collapses into a "Browse" menu button.
pub(crate) const SIDEBAR_MIN_VIEWPORT: f32 = 760.0;
/// Maximum characters allowed in a single folder name.
pub(crate) const MAX_FOLDER_NAME_CHARS: usize = 48;

const PRIMARY_ROW_HEIGHT: f32 = 42.0;
const PRIMARY_POPUP_ROW_HEIGHT: f32 = 34.0;
const TREE_ROW_HEIGHT: f32 = 36.0;
const TREE_POPUP_ROW_HEIGHT: f32 = 32.0;
const INDENT: f32 = 16.0;
const FOLDER_CARD_HEIGHT: f32 = 188.0;
const FOLDER_CAPTION_HEIGHT: f32 = 50.0;
const SIDEBAR_FOOTER_HEIGHT: f32 = 28.0;
/// Keeps the sidebar footer close to the bottom edge instead of floating above a
/// wide bottom margin.
const SIDEBAR_FRAME_MARGIN: Margin = Margin {
    left: 14,
    right: 14,
    top: 14,
    bottom: 4,
};
const SIDEBAR_FOOTER_ICON_DIM: f32 = 12.0;
const SIDEBAR_FOOTER_ICON_GAP: f32 = 5.0;
const SIDEBAR_FOOTER_SOCIAL_GAP: f32 = 8.0;
pub(crate) const FOLDER_NAV_ICON_ASPECT: f32 = 20.0 / 24.0;

/// External link activated from the Home sidebar footer, if any.
enum SidebarFooterLink {
    None,
    Website,
    Community,
}

// ---------------------------------------------------------------------------
// Folder paths
// ---------------------------------------------------------------------------

/// Parent path of `path` (`""` for top-level folders).
pub(crate) fn folder_parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// Last segment (display name) of `path`.
pub(crate) fn folder_leaf(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, leaf)| leaf)
}

/// Number of segments in `path` (`0` for the top level).
pub(crate) fn folder_depth(path: &str) -> usize {
    if path.is_empty() {
        0
    } else {
        path.split('/').count()
    }
}

/// Joins a parent path and a single folder name.
pub(crate) fn join_folder(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// Human-friendly path such as `School / Math`.
pub(crate) fn display_folder_path(path: &str) -> String {
    path.replace('/', " / ")
}

/// Returns `true` when `candidate` is `ancestor` itself or nested anywhere inside it.
pub(crate) fn path_within(candidate: &str, ancestor: &str) -> bool {
    if candidate.is_empty() || ancestor.is_empty() {
        return false;
    }
    if candidate.eq_ignore_ascii_case(ancestor) {
        return true;
    }
    let head_matches = candidate
        .get(..ancestor.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(ancestor));
    head_matches && candidate.as_bytes().get(ancestor.len()) == Some(&b'/')
}

/// Remaps `path` from `old_root` to `new_root` when `path` is `old_root` or nested inside it.
pub(crate) fn remap_folder_path(path: &str, old_root: &str, new_root: &str) -> Option<String> {
    if !path_within(path, old_root) {
        return None;
    }
    let suffix = path.get(old_root.len()..).unwrap_or("");
    Some(format!("{new_root}{suffix}"))
}

/// Validates renaming or moving `target` to `name` inside `target_parent`,
/// guarding cycles, duplicate names, depth limits, and path-length limits for descendants.
pub(crate) fn validate_folder_relocation(
    target: &str,
    name: &str,
    target_parent: &str,
    existing: &[String],
) -> Result<String, String> {
    if target.is_empty() {
        return Err("This folder no longer exists.".to_string());
    }
    if path_within(target_parent, target) {
        return Err("A folder can't be moved inside itself.".to_string());
    }
    let new_path = validate_folder_name(name, target_parent, existing, Some(target))?;
    for folder in existing {
        if path_within(folder, target)
            && !folder.eq_ignore_ascii_case(target)
            && let Some(remapped) = remap_folder_path(folder, target, &new_path)
        {
            if folder_depth(&remapped) > MAX_FOLDER_DEPTH {
                return Err(format!(
                    "Moving this folder would push a subfolder past the maximum depth of {MAX_FOLDER_DEPTH} subfolders."
                ));
            }
            if remapped.chars().count() > MAX_FOLDER_PATH_CHARS {
                return Err(format!(
                    "This change would push a subfolder past the {MAX_FOLDER_PATH_CHARS}-character path limit."
                ));
            }
        }
    }
    Ok(new_path)
}

/// Updates the open Library scope and collapsed folder list after renaming or moving a folder.
pub(crate) fn remap_folder_view_state(app: &mut PaperCraftApp, old_path: &str, new_path: &str) {
    if let LibraryScope::Folder(open) = current_scope(app)
        && let Some(moved) = remap_folder_path(&open, old_path, new_path)
    {
        set_scope(app, LibraryScope::Folder(moved));
    }
    for collapsed in &mut app.view.library_collapsed_folders {
        if let Some(moved) = remap_folder_path(collapsed, old_path, new_path) {
            *collapsed = moved;
        }
    }
    crate::navigation::remap_folder_in_history(app, old_path, new_path);
}

/// Every folder known to the library (explicit folders plus folders referenced by
/// notebooks), parents included, sorted as a depth-first tree.
pub(crate) fn known_library_folders(app: &PaperCraftApp) -> Vec<String> {
    let mut raw = app.session.prefs.library_folders.clone();
    raw.extend(
        app.session
            .notebooks
            .iter()
            .filter(|doc| !doc.folder_path.is_empty())
            .map(|doc| doc.folder_path.clone()),
    );
    let mut folders = sanitize_library_folders(&raw);
    folders.sort_by_cached_key(|path| {
        path.split('/')
            .map(str::to_lowercase)
            .collect::<Vec<String>>()
    });
    folders
}

/// Checks a folder name typed by the user and returns the full path it would create.
///
/// `ignore` is the folder being renamed, so it never collides with itself.
pub(crate) fn validate_folder_name(
    name: &str,
    parent: &str,
    existing: &[String],
    ignore: Option<&str>,
) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Type a name for the folder.".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err("Folder names can't contain / or \\ characters.".to_string());
    }
    if trimmed == "." || trimmed == ".." || trimmed.chars().any(char::is_control) {
        return Err("Choose a different folder name.".to_string());
    }
    if trimmed.chars().count() > MAX_FOLDER_NAME_CHARS {
        return Err(format!(
            "Keep folder names to {MAX_FOLDER_NAME_CHARS} characters or fewer."
        ));
    }
    if folder_depth(parent) + 1 > MAX_FOLDER_DEPTH {
        return Err(format!(
            "Folders can be nested up to {MAX_FOLDER_DEPTH} levels deep."
        ));
    }
    let path = join_folder(parent, trimmed);
    if path.chars().count() > MAX_FOLDER_PATH_CHARS {
        return Err(
            "This location is nested too deeply. Pick a shorter name or place.".to_string(),
        );
    }
    let is_ignored = |folder: &str| ignore.is_some_and(|skip| skip.eq_ignore_ascii_case(folder));
    if existing
        .iter()
        .any(|folder| folder.eq_ignore_ascii_case(&path) && !is_ignored(folder))
    {
        return Err(format!("A folder named \"{trimmed}\" already exists here."));
    }
    if ignore.is_none() && existing.len() >= MAX_LIBRARY_FOLDERS {
        return Err(format!(
            "You have reached the limit of {MAX_LIBRARY_FOLDERS} folders."
        ));
    }
    Ok(path)
}

// ---------------------------------------------------------------------------
// Folder color styling (theme-safe contrast for custom folder tints)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub(crate) struct FolderVisualColors {
    /// Exact user-chosen folder color (or active theme accent by default), never darkened by theme contrast.
    pub(crate) fill: Color32,
    pub(crate) icon: Color32,
    pub(crate) on_icon: Color32,
    pub(crate) emoji_on_icon: Color32,
    pub(crate) soft_fill: Color32,
    pub(crate) selected_text: Color32,
}

fn color32_to_doc(c: Color32) -> Color {
    Color::from_rgba8(c.r(), c.g(), c.b(), c.a())
}

fn ensure_contrast(color: Color, bg: Color, min_ratio: f32) -> Color {
    let c = color.sanitized().with_alpha(1.0);
    let bg_is_dark = relative_luminance(bg) < 0.25;
    let candidate = adjust_oklch_lightness_for_contrast(c, &[bg], min_ratio, Some(bg_is_dark));
    let bg32 = to_color32(bg);
    if crate::theme::wcag_contrast(to_color32(candidate), bg32) >= min_ratio {
        candidate
    } else {
        // Re-solve with a tiny buffer to absorb 8-bit sRGB rounding.
        adjust_oklch_lightness_for_contrast(c, &[bg], min_ratio + 0.12, Some(bg_is_dark))
    }
}

pub(crate) fn folder_visual_colors(custom: Option<Color>, t: &Tokens) -> FolderVisualColors {
    let Some(raw) = custom else {
        return FolderVisualColors {
            fill: t.accent,
            icon: t.accent,
            on_icon: t.on_accent,
            emoji_on_icon: crate::icons::same_hue_contrast_fg(t.accent),
            soft_fill: t.accent_soft,
            selected_text: t.accent,
        };
    };
    let clean = raw.sanitized().with_alpha(1.0);
    let fill = to_color32(clean);
    let surface = color32_to_doc(t.toolbar_bg);
    let icon_doc = ensure_contrast(clean, surface, 1.85);
    let icon = to_color32(icon_doc);
    let dark_fg = Color32::from_rgb(0x18, 0x1A, 0x1F);
    let on_icon = if crate::theme::wcag_contrast(Color32::WHITE, fill)
        >= crate::theme::wcag_contrast(dark_fg, fill)
    {
        Color32::WHITE
    } else {
        dark_fg
    };
    let fill_ok_l = oklch_lightness(clean);
    let soft_alpha = if t.is_dark {
        0.22
    } else {
        let pastel_boost = ((fill_ok_l - 0.68) / 0.27).clamp(0.0, 1.0);
        0.14 + 0.28 * pastel_boost
    };
    let soft_fill = crate::motion::lerp_color(t.field_bg, fill, soft_alpha);
    let soft_doc = color32_to_doc(soft_fill);
    let text_doc = ensure_contrast(clean, soft_doc, 4.5);
    FolderVisualColors {
        fill,
        icon,
        on_icon,
        emoji_on_icon: crate::icons::same_hue_contrast_fg(fill),
        soft_fill,
        selected_text: to_color32(text_doc),
    }
}

// ---------------------------------------------------------------------------
// Folder tree model
// ---------------------------------------------------------------------------

/// One folder in the library tree with its notebook counts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FolderNode {
    pub(crate) path: String,
    /// `0` for top-level folders.
    pub(crate) depth: usize,
    /// Number of direct subfolders.
    pub(crate) subfolders: usize,
    /// Notebooks stored directly in this folder.
    pub(crate) direct_notebooks: usize,
    /// Notebooks stored in this folder or any subfolder.
    pub(crate) total_notebooks: usize,
    /// Optional custom display color assigned by the user.
    pub(crate) color: Option<Color>,
    /// Optional Lucide icon preset (or legacy emoji) assigned by the user.
    pub(crate) icon: Option<String>,
}

impl FolderNode {
    pub(crate) fn name(&self) -> &str {
        folder_leaf(&self.path)
    }

    /// Short summary such as `3 notebooks · 1 folder`.
    pub(crate) fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.total_notebooks > 0 {
            parts.push(plural(self.total_notebooks, "notebook", "notebooks"));
        }
        if self.subfolders > 0 {
            parts.push(plural(self.subfolders, "folder", "folders"));
        }
        if parts.is_empty() {
            "Empty folder".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

pub(crate) fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Builds the full folder tree in depth-first display order.
pub(crate) fn folder_tree(app: &PaperCraftApp) -> Vec<FolderNode> {
    let folders = known_library_folders(app);
    folders
        .iter()
        .map(|path| FolderNode {
            path: path.clone(),
            depth: folder_depth(path).saturating_sub(1),
            subfolders: folders
                .iter()
                .filter(|other| folder_parent(other).eq_ignore_ascii_case(path))
                .count(),
            direct_notebooks: app
                .session
                .notebooks
                .iter()
                .filter(|doc| doc.folder_path.eq_ignore_ascii_case(path))
                .count(),
            total_notebooks: app
                .session
                .notebooks
                .iter()
                .filter(|doc| path_within(&doc.folder_path, path))
                .count(),
            color: app.session.prefs.folder_color(path),
            icon: app.session.prefs.folder_icon(path).map(str::to_string),
        })
        .collect()
}

/// Direct subfolders of `parent` (`""` = top level).
pub(crate) fn subfolders_of(tree: &[FolderNode], parent: &str) -> Vec<FolderNode> {
    tree.iter()
        .filter(|node| folder_parent(&node.path).eq_ignore_ascii_case(parent))
        .cloned()
        .collect()
}

fn is_collapsed(app: &PaperCraftApp, path: &str) -> bool {
    app.view
        .library_collapsed_folders
        .iter()
        .any(|collapsed| collapsed.eq_ignore_ascii_case(path))
}

fn hidden_by_collapsed_ancestor(app: &PaperCraftApp, path: &str) -> bool {
    let mut current = folder_parent(path);
    while !current.is_empty() {
        if is_collapsed(app, current) {
            return true;
        }
        current = folder_parent(current);
    }
    false
}

// ---------------------------------------------------------------------------
// Library scope (the place currently open in the library)
// ---------------------------------------------------------------------------

/// The single place currently open in the Library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LibraryScope {
    All,
    Favorites,
    Unfiled,
    Trash,
    Folder(String),
    Tag(String),
}

impl LibraryScope {
    pub(crate) fn motion_key(&self) -> String {
        match self {
            Self::All => "all".to_string(),
            Self::Favorites => "favorites".to_string(),
            Self::Unfiled => "unfiled".to_string(),
            Self::Trash => "trash".to_string(),
            Self::Folder(path) => format!("folder:{}", path.to_lowercase()),
            Self::Tag(tag) => format!("tag:{}", tag.to_lowercase()),
        }
    }

    pub(crate) fn title(&self) -> String {
        match self {
            Self::All => "Library".to_string(),
            Self::Favorites => "Favorites".to_string(),
            Self::Unfiled => "Unfiled".to_string(),
            Self::Trash => "Trash".to_string(),
            Self::Folder(path) => folder_leaf(path).to_string(),
            Self::Tag(tag) => format!("#{tag}"),
        }
    }

    pub(crate) fn icon(&self) -> Icon {
        match self {
            Self::All => Icon::Library,
            Self::Favorites => Icon::Star,
            Self::Unfiled => Icon::Inbox,
            Self::Trash => Icon::Trash,
            Self::Folder(_) => Icon::FolderOpen,
            Self::Tag(_) => Icon::Tag,
        }
    }

    pub(crate) fn description(&self) -> Option<&'static str> {
        match self {
            Self::Trash => Some(
                "Deleted notebooks stay in Trash for 30 days and are removed automatically when they expire. Restore a notebook any time before then.",
            ),
            Self::All | Self::Favorites | Self::Unfiled | Self::Folder(_) | Self::Tag(_) => None,
        }
    }
}

/// Reads the place currently open in the Library from view state.
pub(crate) fn current_scope(app: &PaperCraftApp) -> LibraryScope {
    if app.view.library_show_trash {
        return LibraryScope::Trash;
    }
    match app.view.library_folder_filter.as_deref() {
        Some("") => return LibraryScope::Unfiled,
        Some(path) => return LibraryScope::Folder(path.to_string()),
        None => {}
    }
    if app.view.library_favorites_only {
        return LibraryScope::Favorites;
    }
    if let Some(tag) = &app.view.library_tag_filter {
        return LibraryScope::Tag(tag.clone());
    }
    LibraryScope::All
}

/// Opens `scope`, replacing whichever place was open before.
pub(crate) fn set_scope(app: &mut PaperCraftApp, scope: LibraryScope) {
    app.view.library_show_trash = false;
    app.view.library_favorites_only = false;
    app.view.library_folder_filter = None;
    app.view.library_tag_filter = None;
    match scope {
        LibraryScope::All => {}
        LibraryScope::Favorites => app.view.library_favorites_only = true,
        LibraryScope::Unfiled => app.view.library_folder_filter = Some(String::new()),
        LibraryScope::Trash => app.view.library_show_trash = true,
        LibraryScope::Folder(path) => {
            // Reveal the opened folder in the sidebar tree.
            app.view.library_collapsed_folders.retain(|collapsed| {
                !path_within(&path, collapsed) || collapsed.eq_ignore_ascii_case(&path)
            });
            app.view.library_folder_filter = Some(path);
        }
        LibraryScope::Tag(tag) => app.view.library_tag_filter = Some(tag),
    }
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

/// Payload carried while a notebook is dragged across the Library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotebookDragPayload {
    pub(crate) index: usize,
}

/// A deferred Library interaction, applied once drawing has finished.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LibraryAction {
    Navigate(LibraryScope),
    ToggleCollapse(String),
    NewFolder {
        parent: String,
        move_notebook: Option<usize>,
    },
    RenameFolder(String),
    MoveFolder {
        old_path: String,
        new_path: String,
    },
    OpenFolderColorCustom(String),
    SetFolderColor {
        path: String,
        color: Option<Color>,
    },
    DeleteFolder(String),
    OpenTagColor(String),
    OpenTagColorCustom(String),
    SetTagColor {
        tag: String,
        color: Option<Color>,
    },
    MoveNotebook {
        index: usize,
        folder: String,
    },
    FavoriteNotebook(usize),
    TrashNotebook(usize),
}

/// Applies a deferred Library interaction through engine commands and dialogs.
pub(crate) fn apply_library_action(app: &mut PaperCraftApp, action: LibraryAction) {
    match action {
        LibraryAction::Navigate(scope) => crate::navigation::navigate_library_scope(app, scope),
        LibraryAction::ToggleCollapse(path) => {
            let before = app.view.library_collapsed_folders.len();
            app.view
                .library_collapsed_folders
                .retain(|collapsed| !collapsed.eq_ignore_ascii_case(&path));
            if app.view.library_collapsed_folders.len() == before {
                app.view.library_collapsed_folders.push(path);
            }
        }
        LibraryAction::NewFolder {
            parent,
            move_notebook,
        } => crate::folder_modals::open_new_folder(app, &parent, move_notebook),
        LibraryAction::RenameFolder(path) => crate::folder_modals::open_rename_folder(app, &path),
        LibraryAction::MoveFolder { old_path, new_path } => {
            if !old_path.eq_ignore_ascii_case(&new_path)
                && app
                    .session
                    .execute(
                        "library.folder.rename",
                        &json!({ "old_path": old_path, "new_path": new_path }),
                    )
                    .is_ok()
            {
                remap_folder_view_state(app, &old_path, &new_path);
            }
        }
        LibraryAction::OpenFolderColorCustom(path) => {
            crate::folder_modals::open_folder_color_custom(app, &path);
        }
        LibraryAction::SetFolderColor { path, color } => {
            let payload = match color {
                Some(c) => json!({ "path": path, "color": c }),
                None => json!({ "path": path, "clear": true }),
            };
            let _ = app.session.execute("library.folder.setColor", &payload);
        }
        LibraryAction::DeleteFolder(path) => crate::folder_modals::open_delete_folder(app, &path),
        LibraryAction::OpenTagColor(tag) => {
            crate::folder_modals::open_tag_color(app, &tag);
        }
        LibraryAction::OpenTagColorCustom(tag) => {
            crate::folder_modals::open_tag_color_custom(app, &tag);
        }
        LibraryAction::SetTagColor { tag, color } => {
            let payload = match color {
                Some(c) => json!({ "tag": tag, "color": c }),
                None => json!({ "tag": tag, "clear": true }),
            };
            let _ = app.session.execute("library.tag.setColor", &payload);
        }
        LibraryAction::MoveNotebook { index, folder } => {
            let _ = move_notebook_to_folder(app, index, &folder);
        }
        LibraryAction::FavoriteNotebook(index) => {
            let _ = app.session.execute(
                "notebook.setMetadata",
                &json!({ "index": index, "favorite": true }),
            );
        }
        LibraryAction::TrashNotebook(index) => {
            if let Some(doc) = app.session.notebooks.get(index).cloned() {
                app.view.pending_delete_notebook = Some(doc);
                modal::open(app, ActiveModal::ConfirmDeleteNotebook);
            }
        }
    }
}

/// Moves notebook `index` into `folder` (`""` = Unfiled). Returns `true` if it moved.
pub(crate) fn move_notebook_to_folder(app: &mut PaperCraftApp, index: usize, folder: &str) -> bool {
    let Some(doc) = app.session.notebooks.get(index) else {
        return false;
    };
    if doc.folder_path == folder {
        return false;
    }
    app.session
        .execute(
            "notebook.setMetadata",
            &json!({ "index": index, "folder_path": folder }),
        )
        .is_ok()
}

// ---------------------------------------------------------------------------
// Shared drawing helpers
// ---------------------------------------------------------------------------

pub(crate) fn truncated_galley(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = max_width.max(8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

/// Full-width menu entry with a leading icon, used by folder and notebook menus.
pub(crate) fn menu_item(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    danger: bool,
    t: &Tokens,
) -> egui::Response {
    menu_item_tinted(ui, icon, None, label, enabled, danger, t)
}

fn menu_item_tinted(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_color: Option<Color32>,
    label: &str,
    enabled: bool,
    danger: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().clamp(60.0, 320.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), hovered);
        let press_t = crate::motion::press_factor(ui.ctx(), resp.id.with("prs"), pressed);
        let fg = if !enabled {
            t.text_muted.gamma_multiply(0.55)
        } else if danger {
            t.danger_fg
        } else {
            t.text
        };
        let icon_fg = match (icon_color, enabled) {
            (Some(c), true) => c,
            (Some(c), false) => c.gamma_multiply(0.55),
            (None, _) => fg,
        };
        let active_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
        if active_t > 0.01 {
            let target_fill = if danger {
                t.danger_bg
            } else {
                t.border.gamma_multiply(0.48)
            };
            crate::squircle::paint_squircle_filled(
                ui.painter(),
                rect.shrink(0.3 * press_t),
                7.0,
                crate::motion::lerp_color(Color32::TRANSPARENT, target_fill, active_t),
            );
        }
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(14.5));
        paint_icon(ui.painter(), icon_rect, icon, icon_fg);
        let galley = truncated_galley(ui, label, 13.0, fg, rect.width() - 38.0);
        ui.painter().galley(
            pos2(rect.left() + 30.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn menu_separator(ui: &mut egui::Ui, t: &Tokens) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, t.hairline()),
    );
    ui.add_space(3.0);
}

fn same_rgb(a: Color, b: Color) -> bool {
    a.to_rgba8()[..3] == b.to_rgba8()[..3]
}

#[derive(Clone, Copy)]
enum QuickColorTarget<'a> {
    Folder(&'a str),
    Tag(&'a str),
}

impl QuickColorTarget<'_> {
    fn default_tooltip(self) -> &'static str {
        match self {
            Self::Folder(_) => "Default folder color",
            Self::Tag(_) => "Default tag color",
        }
    }

    fn custom_tooltip(self) -> &'static str {
        match self {
            Self::Folder(_) => "Custom folder color — Open color picker",
            Self::Tag(_) => "Custom tag color — Open color picker",
        }
    }

    fn custom_action(self) -> LibraryAction {
        match self {
            Self::Folder(path) => LibraryAction::OpenFolderColorCustom(path.to_string()),
            Self::Tag(tag) => LibraryAction::OpenTagColorCustom(tag.to_string()),
        }
    }

    fn action(self, color: Option<Color>) -> LibraryAction {
        match self {
            Self::Folder(path) => LibraryAction::SetFolderColor {
                path: path.to_string(),
                color,
            },
            Self::Tag(tag) => LibraryAction::SetTagColor {
                tag: tag.to_string(),
                color,
            },
        }
    }
}

fn draw_menu_quick_colors(
    ui: &mut egui::Ui,
    target: QuickColorTarget<'_>,
    current_color: Option<Color>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new("Quick Color").size(11.5).color(t.text_muted));
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.x = 2.0;

        let is_preset = current_color.is_some_and(|c| {
            FOLDER_COLOR_PRESETS
                .iter()
                .filter_map(|&(_, hex)| Color::from_hex(hex))
                .any(|preset| same_rgb(c, preset))
        });
        let custom_selected = current_color.is_some() && !is_preset;
        let custom_preview = current_color
            .filter(|_| custom_selected)
            .unwrap_or_else(|| Color::from_hex("#EF233C").unwrap_or(Color::BLACK));
        if crate::toolbar::wildcard_dot_sized(
            ui,
            Vec2::splat(20.0),
            custom_preview,
            custom_selected,
            target.custom_tooltip(),
            t,
        )
        .clicked()
        {
            actions.push(target.custom_action());
            ui.close();
        }

        crate::toolbar::swatch_hairline_divider(ui, Vec2::new(7.0, 20.0), false, t);

        let (def_rect, def_resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        if ui.is_rect_visible(def_rect) {
            let hov_t =
                crate::motion::hover_factor(ui.ctx(), def_resp.id.with("hov"), def_resp.hovered());
            let sel_t = crate::motion::hover_factor(
                ui.ctx(),
                def_resp.id.with("sel"),
                current_color.is_none(),
            );
            let p = ui.painter();
            let ring_t = sel_t.max(hov_t * 0.45);
            if ring_t > 0.01 {
                let ring_c =
                    crate::motion::lerp_color(t.text_muted.gamma_multiply(0.55), t.accent, sel_t)
                        .gamma_multiply(ring_t);
                p.circle_stroke(
                    def_rect.center(),
                    crate::motion::lerp_f32(7.6, 8.3, sel_t),
                    Stroke::new(crate::motion::lerp_f32(1.0, 1.8, sel_t), ring_c),
                );
            }
            p.circle_filled(def_rect.center(), 6.5, t.panel_bg);
            p.circle_stroke(
                def_rect.center(),
                6.5,
                Stroke::new(
                    0.9,
                    crate::motion::lerp_color(t.border, t.text_muted, hov_t * 0.45),
                ),
            );
            let offset = Vec2::splat(3.8);
            p.line_segment(
                [def_rect.center() - offset, def_rect.center() + offset],
                Stroke::new(1.1, t.text_muted),
            );
        }
        if def_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(target.default_tooltip())
            .clicked()
        {
            actions.push(target.action(None));
            ui.close();
        }

        for &(name, hex) in FOLDER_COLOR_PRESETS {
            let Some(swatch) = Color::from_hex(hex) else {
                continue;
            };
            let active = current_color.is_some_and(|c| same_rgb(c, swatch));
            let tip = format!("{name} ({hex})");
            if crate::toolbar::color_dot_sized(ui, Vec2::splat(20.0), swatch, active, &tip, t)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(target.action(Some(swatch)));
                ui.close();
            }
        }
    });
    ui.add_space(2.0);
}

/// Contents of a folder's action menu (`...` button and right-click).
pub(crate) fn folder_menu_contents(
    ui: &mut egui::Ui,
    node: &FolderNode,
    tree: &[FolderNode],
    can_add_folder: bool,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    if menu_item(ui, Icon::FolderOpen, "Open", true, false, t).clicked() {
        actions.push(LibraryAction::Navigate(LibraryScope::Folder(
            node.path.clone(),
        )));
        ui.close();
    }
    let nested_ok = can_add_folder && node.depth + 1 < MAX_FOLDER_DEPTH;
    if menu_item(
        ui,
        Icon::FolderPlus,
        "New Subfolder...",
        nested_ok,
        false,
        t,
    )
    .clicked()
    {
        actions.push(LibraryAction::NewFolder {
            parent: node.path.clone(),
            move_notebook: None,
        });
        ui.close();
    }
    if menu_item(ui, Icon::FolderPen, "Edit Folder...", true, false, t).clicked() {
        actions.push(LibraryAction::RenameFolder(node.path.clone()));
        ui.close();
    }
    menu_separator(ui, t);
    draw_menu_quick_colors(
        ui,
        QuickColorTarget::Folder(&node.path),
        node.color,
        t,
        actions,
    );
    menu_separator(ui, t);
    move_folder_menu_contents(ui, node, tree, t, actions);
    menu_separator(ui, t);
    if menu_item(ui, Icon::Trash, "Delete Folder...", true, true, t).clicked() {
        actions.push(LibraryAction::DeleteFolder(node.path.clone()));
        ui.close();
    }
}

/// Contents of a folder's "Move to" menu section, matching the notebook move list.
fn move_folder_menu_contents(
    ui: &mut egui::Ui,
    node: &FolderNode,
    tree: &[FolderNode],
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    ui.label(RichText::new("Move to").size(11.5).color(t.text_muted));
    ui.add_space(2.0);
    let existing: Vec<String> = tree.iter().map(|entry| entry.path.clone()).collect();
    let current_parent = folder_parent(&node.path);
    let move_folder_scroll_id =
        ui.make_persistent_id(("papercraft_move_folder_scroll", node.path.to_lowercase()));
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), move_folder_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("papercraft_move_folder_scroll", node.path.to_lowercase()))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_height(220.0)
        .auto_shrink([false, true]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(ui, |ui| {
        let at_top = current_parent.is_empty();
        let top_target = if at_top {
            Err("Already at the top level".to_string())
        } else {
            validate_folder_relocation(&node.path, node.name(), "", &existing)
        };
        let top_resp = menu_item(
            ui,
            Icon::Library,
            "Library (top level)",
            top_target.is_ok(),
            false,
            t,
        );
        let top_resp = match &top_target {
            Ok(_) => top_resp.on_hover_text("Move this folder to the top level"),
            Err(reason) => top_resp.on_hover_text(reason),
        };
        if let Ok(dest) = top_target
            && top_resp.clicked()
        {
            actions.push(LibraryAction::MoveFolder {
                old_path: node.path.clone(),
                new_path: dest,
            });
            ui.close();
        }

        let compact_indent = ui.available_width() < 240.0;
        for candidate in tree {
            if path_within(&candidate.path, &node.path) {
                continue;
            }
            let here = candidate.path.eq_ignore_ascii_case(current_parent);
            let move_target = if here {
                None
            } else {
                Some(validate_folder_relocation(
                    &node.path,
                    node.name(),
                    &candidate.path,
                    &existing,
                ))
            };
            let enabled = matches!(move_target, Some(Ok(_)));
            let icon = if here { Icon::FolderOpen } else { Icon::Folder };
            let label = if here {
                format!("{} (current)", candidate.name())
            } else {
                candidate.name().to_string()
            };
            let icon_color = Some(folder_visual_colors(candidate.color, t).icon);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let indent_px = if compact_indent {
                    candidate.depth.min(4) as f32 * 10.0
                } else {
                    candidate.depth as f32 * INDENT
                };
                ui.add_space(indent_px);
                let resp = menu_item_tinted(ui, icon, icon_color, &label, enabled, false, t);
                match move_target {
                    Some(Ok(dest)) => {
                        if resp
                            .on_hover_text(format!(
                                "Move to Library / {}",
                                display_folder_path(&dest)
                            ))
                            .clicked()
                        {
                            actions.push(LibraryAction::MoveFolder {
                                old_path: node.path.clone(),
                                new_path: dest,
                            });
                            ui.close();
                        }
                    }
                    Some(Err(reason)) => {
                        let _ = resp.on_hover_text(reason);
                    }
                    None => {}
                }
            });
        }
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 4.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_simple(
            ui,
            &scroll_out,
            rail_rect,
            1.5,
            crate::scrollbar::ScrollBarVariant::Slim,
            t,
        );
    }
}

/// Contents of a tag's action menu (`...` button and right-click).
pub(crate) fn tag_menu_contents(
    ui: &mut egui::Ui,
    tag: &str,
    color: Option<Color>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    if menu_item(ui, Icon::Tag, "Open", true, false, t).clicked() {
        actions.push(LibraryAction::Navigate(LibraryScope::Tag(tag.to_string())));
        ui.close();
    }
    if menu_item_tinted(
        ui,
        Icon::Palette,
        color.map(|c| folder_visual_colors(Some(c), t).icon),
        "Tag Color...",
        true,
        false,
        t,
    )
    .clicked()
    {
        actions.push(LibraryAction::OpenTagColor(tag.to_string()));
        ui.close();
    }
    menu_separator(ui, t);
    draw_menu_quick_colors(ui, QuickColorTarget::Tag(tag), color, t, actions);
}

/// Contents of a notebook's "Move to Folder" menu.
pub(crate) fn move_to_folder_menu_contents(
    ui: &mut egui::Ui,
    index: usize,
    current_folder: &str,
    tree: &[FolderNode],
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    ui.label(RichText::new("Move to").size(11.5).color(t.text_muted));
    ui.add_space(2.0);
    let move_scroll_id = ui.make_persistent_id(("papercraft_move_to_folder_scroll", index));
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), move_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("papercraft_move_to_folder_scroll", index))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_height(280.0)
        .auto_shrink([false, true]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(ui, |ui| {
        let unfiled_here = current_folder.is_empty();
        if menu_item(ui, Icon::Inbox, "Unfiled", !unfiled_here, false, t)
            .on_hover_text("Take the notebook out of every folder")
            .clicked()
        {
            actions.push(LibraryAction::MoveNotebook {
                index,
                folder: String::new(),
            });
            ui.close();
        }
        let compact_indent = ui.available_width() < 240.0;
        for node in tree {
            let here = node.path.eq_ignore_ascii_case(current_folder);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let indent_px = if compact_indent {
                    node.depth.min(4) as f32 * 10.0
                } else {
                    node.depth as f32 * INDENT
                };
                ui.add_space(indent_px);
                let icon = if here { Icon::FolderOpen } else { Icon::Folder };
                let label = if here {
                    format!("{} (current)", node.name())
                } else {
                    node.name().to_string()
                };
                let icon_color = Some(folder_visual_colors(node.color, t).icon);
                if menu_item_tinted(ui, icon, icon_color, &label, !here, false, t).clicked() {
                    actions.push(LibraryAction::MoveNotebook {
                        index,
                        folder: node.path.clone(),
                    });
                    ui.close();
                }
            });
        }
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 4.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_simple(
            ui,
            &scroll_out,
            rail_rect,
            1.5,
            crate::scrollbar::ScrollBarVariant::Slim,
            t,
        );
    }
    menu_separator(ui, t);
    if menu_item(
        ui,
        Icon::FolderPlus,
        "New Folder...",
        tree.len() < MAX_LIBRARY_FOLDERS,
        false,
        t,
    )
    .on_hover_text("Create a folder and move this notebook into it")
    .clicked()
    {
        actions.push(LibraryAction::NewFolder {
            parent: String::new(),
            move_notebook: Some(index),
        });
        ui.close();
    }
}

/// Floating label that follows the pointer while a notebook is dragged.
pub(crate) fn paint_drag_ghost(ctx: &egui::Context, title: &str, t: &Tokens) {
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    egui::Area::new(egui::Id::unique("papercraft_notebook_drag_ghost"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pos + Vec2::new(16.0, 12.0))
        .fade_in(false)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(t.field_bg)
                .stroke(Stroke::new(1.5, t.accent))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow)
                .show(ui, |ui| {
                    ui.set_max_width(240.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        paint_icon(ui.painter(), icon_rect, Icon::Notebook, t.accent_icon_fg());
                        ui.add(
                            egui::Label::new(
                                RichText::new(title).size(12.5).strong().color(t.text),
                            )
                            .truncate(),
                        );
                    });
                    ui.label(
                        RichText::new("Drop on a folder to move it")
                            .size(10.5)
                            .color(t.text_muted),
                    );
                });
        });
}

// ---------------------------------------------------------------------------
// Sidebar navigation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expander {
    None,
    Leaf,
    Collapsed,
    Expanded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropKind {
    None,
    Accept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavRowTier {
    Primary,
    Tree,
}

#[derive(Clone, Copy, Debug)]
struct NavRowMetrics {
    height: f32,
    icon_size: f32,
    font_size: f32,
    left_pad: f32,
    icon_gap: f32,
    corner_radius: u8,
    chevron_size: f32,
    count_font_size: f32,
    slot_width: f32,
}

fn nav_row_metrics(tier: NavRowTier, mode: NavMode) -> NavRowMetrics {
    match (tier, mode) {
        (NavRowTier::Primary, NavMode::Sidebar) => NavRowMetrics {
            height: PRIMARY_ROW_HEIGHT,
            icon_size: 20.0,
            font_size: 14.5,
            left_pad: 12.0,
            icon_gap: 12.0,
            corner_radius: 10,
            chevron_size: 15.0,
            count_font_size: 12.0,
            slot_width: 28.0,
        },
        (NavRowTier::Primary, NavMode::Popup) => NavRowMetrics {
            height: PRIMARY_POPUP_ROW_HEIGHT,
            icon_size: 17.5,
            font_size: 13.5,
            left_pad: 10.0,
            icon_gap: 10.0,
            corner_radius: 8,
            chevron_size: 14.0,
            count_font_size: 11.5,
            slot_width: 26.0,
        },
        (NavRowTier::Tree, NavMode::Sidebar) => NavRowMetrics {
            height: TREE_ROW_HEIGHT,
            icon_size: 18.0,
            font_size: 13.5,
            left_pad: 10.0,
            icon_gap: 10.0,
            corner_radius: 9,
            chevron_size: 15.0,
            count_font_size: 11.5,
            slot_width: 28.0,
        },
        (NavRowTier::Tree, NavMode::Popup) => NavRowMetrics {
            height: TREE_POPUP_ROW_HEIGHT,
            icon_size: 16.0,
            font_size: 12.5,
            left_pad: 8.0,
            icon_gap: 8.0,
            corner_radius: 8,
            chevron_size: 14.0,
            count_font_size: 11.0,
            slot_width: 26.0,
        },
    }
}

struct NavRowSpec<'a> {
    id: egui::Id,
    tier: NavRowTier,
    mode: NavMode,
    icon: Icon,
    label: &'a str,
    count: Option<usize>,
    depth: usize,
    selected: bool,
    expander: Expander,
    menu_tooltip: Option<&'a str>,
    drop: DropKind,
    muted: bool,
    item_color: Option<Color>,
    tint_icon_at_rest: bool,
    touch_ergonomics: bool,
}

struct NavRowResponse {
    row: egui::Response,
    chevron_clicked: bool,
    more: Option<egui::Response>,
    dropped: Option<usize>,
}

pub(crate) struct MoreSlot {
    pub(crate) rect: Rect,
    pub(crate) radius: u8,
    pub(crate) id: egui::Id,
    pub(crate) visible: bool,
    pub(crate) hovered: bool,
}

pub(crate) fn paint_more_slot(ui: &egui::Ui, slot: MoreSlot, t: &Tokens) -> f32 {
    let vis_t = crate::motion::hover_factor(ui.ctx(), slot.id.with("vis"), slot.visible);
    let hov_t = crate::motion::hover_factor(ui.ctx(), slot.id.with("hov"), slot.hovered);
    if vis_t > 0.02 {
        let p = ui.painter();
        if hov_t > 0.02 {
            p.rect_filled(
                slot.rect,
                CornerRadius::same(slot.radius),
                t.border.gamma_multiply(0.7 * vis_t * hov_t),
            );
        }
        paint_icon(
            p,
            Rect::from_center_size(slot.rect.center(), Vec2::splat(16.0)),
            Icon::More,
            t.icon_fg.gamma_multiply(vis_t),
        );
    }
    vis_t
}

fn nav_row(ui: &mut egui::Ui, spec: &NavRowSpec<'_>, t: &Tokens) -> NavRowResponse {
    let m = nav_row_metrics(spec.tier, spec.mode);
    let width = ui.available_width().max(1.0);
    let (rect, row) = ui.allocate_exact_size(Vec2::new(width, m.height), Sense::click());
    let accepts_drop = spec.drop == DropKind::Accept;
    let drag_over = accepts_drop && row.dnd_hover_payload::<NotebookDragPayload>().is_some();
    let dropped = if accepts_drop {
        row.dnd_release_payload::<NotebookDragPayload>()
            .map(|payload| payload.index)
    } else {
        None
    };
    let pointer_inside = row.contains_pointer();

    let compact_indent = rect.width() < 220.0;
    let indent_step = if compact_indent {
        INDENT.min(11.0)
    } else {
        INDENT
    };
    let effective_depth = if compact_indent {
        spec.depth.min(4)
    } else {
        spec.depth
    };
    let mut x = rect.left() + m.left_pad + effective_depth as f32 * indent_step;
    let chevron_rect = (spec.expander != Expander::None).then(|| {
        let r = Rect::from_center_size(
            pos2(x + m.chevron_size * 0.5, rect.center().y),
            Vec2::splat(m.chevron_size),
        );
        x += m.chevron_size + 4.0;
        r
    });
    let icon_size = if matches!(spec.icon, Icon::FolderSidebar | Icon::FolderSidebarOpen) {
        Vec2::new(m.icon_size, m.icon_size * FOLDER_NAV_ICON_ASPECT)
    } else {
        Vec2::splat(m.icon_size)
    };
    let icon_rect = Rect::from_center_size(pos2(x + m.icon_size * 0.5, rect.center().y), icon_size);
    x += m.icon_size + m.icon_gap;
    let slot_rect = Rect::from_min_max(
        pos2(rect.right() - m.slot_width - 4.0, rect.top() + 4.0),
        pos2(rect.right() - 4.0, rect.bottom() - 4.0),
    );

    let chevron_clicked = match (chevron_rect, spec.expander) {
        (Some(r), Expander::Collapsed | Expander::Expanded) => ui
            .interact(r.expand(4.0), spec.id.with("chevron"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked(),
        _ => false,
    };

    let more_id = spec.id.with("more");
    let menu_open =
        spec.menu_tooltip.is_some() && egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
    let show_more =
        spec.menu_tooltip.is_some() && (pointer_inside || menu_open || spec.touch_ergonomics);
    let more = show_more.then(|| {
        let resp = ui
            .interact(slot_rect, more_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        match spec.menu_tooltip {
            Some(tip) => resp.on_hover_text(tip),
            None => resp,
        }
    });

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hovered = pointer_inside || menu_open;
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            spec.id.with("hov"),
            hovered && !spec.selected && !drag_over,
        );
        let select_t =
            crate::motion::hover_factor(ui.ctx(), spec.id.with("sel"), spec.selected || drag_over);
        let drag_t = crate::motion::hover_factor(ui.ctx(), spec.id.with("dnd"), drag_over);
        let vis = folder_visual_colors(spec.item_color, t);
        let rest_fill =
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hover_t);
        let fill = crate::motion::lerp_color(rest_fill, vis.soft_fill, select_t);
        p.rect_filled(rect, CornerRadius::same(m.corner_radius), fill);
        if drag_t > 0.02 {
            p.rect_stroke(
                rect,
                CornerRadius::same(m.corner_radius),
                Stroke::new(1.5, vis.icon.gamma_multiply(drag_t)),
                StrokeKind::Inside,
            );
        }
        let rest_fg = if spec.muted { t.text_muted } else { t.text };
        let active_label_fg = if spec.item_color.is_some() {
            vis.selected_text
        } else {
            t.text
        };
        let fg = crate::motion::lerp_color(rest_fg, active_label_fg, select_t);
        let icon_fg = if spec.item_color.is_some() || spec.tint_icon_at_rest {
            crate::motion::lerp_color(vis.icon, vis.selected_text, select_t * 0.35)
        } else {
            crate::motion::lerp_color(rest_fg, vis.icon, select_t)
        };
        if let Some(r) = chevron_rect {
            let chevron_icon = match spec.expander {
                Expander::Expanded => Some(Icon::ChevronDown),
                Expander::Collapsed => Some(Icon::NextPage),
                Expander::None | Expander::Leaf => None,
            };
            if let Some(icon) = chevron_icon {
                paint_icon(p, r.shrink(1.0), icon, t.icon_fg_muted);
            }
        }
        paint_icon(p, icon_rect, spec.icon, icon_fg);

        let label_right = rect.right() - m.slot_width - 10.0;
        let galley = truncated_galley(ui, spec.label, m.font_size, fg, label_right - x);
        p.galley(pos2(x, rect.center().y - galley.size().y * 0.5), galley, fg);

        let more_hovered = more.as_ref().is_some_and(egui::Response::hovered) || menu_open;
        let more_vis_t = paint_more_slot(
            ui,
            MoreSlot {
                rect: slot_rect,
                radius: 6,
                id: more_id,
                visible: show_more,
                hovered: more_hovered,
            },
            t,
        );
        if let Some(count) = spec.count.filter(|c| *c > 0)
            && more_vis_t < 0.98
        {
            let count_color = t.text_muted.gamma_multiply(1.0 - more_vis_t);
            let galley = ui.painter().layout_no_wrap(
                count.to_string(),
                FontId::proportional(m.count_font_size),
                count_color,
            );
            p.galley(
                pos2(
                    rect.right() - 12.0 - galley.size().x,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                count_color,
            );
        }
    }

    NavRowResponse {
        row: row.on_hover_cursor(egui::CursorIcon::PointingHand),
        chevron_clicked,
        more,
        dropped,
    }
}

fn sidebar_hairline_divider(ui: &mut egui::Ui, v_pad: f32, t: &Tokens) {
    ui.add_space(v_pad);
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let inset = 8.0_f32.min(width * 0.1);
        ui.painter().hline(
            (rect.left() + inset)..=(rect.right() - inset),
            rect.center().y,
            Stroke::new(1.0, t.border.gamma_multiply(0.55)),
        );
    }
    ui.add_space(v_pad);
}

fn sidebar_primary_heading(ui: &mut egui::Ui, title: &str, t: &Tokens) {
    let width = ui.available_width().max(1.0);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 32.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_space(12.0);
            ui.add(
                egui::Label::new(RichText::new(title).size(22.0).strong().color(t.text)).truncate(),
            );
        },
    );
}

fn section_header(ui: &mut egui::Ui, title: &str, t: &Tokens) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let galley =
        ui.painter()
            .layout_no_wrap(title.to_string(), FontId::proportional(12.0), t.text_muted);
    ui.painter().galley(
        pos2(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5),
        galley,
        t.text_muted,
    );
    resp
}

struct TagEntry {
    name: String,
    count: usize,
    color: Option<Color>,
}

/// Everything the navigation needs, captured up front so drawing never
/// holds a borrow of the app while actions are collected.
struct NavSnapshot {
    scope: LibraryScope,
    all: usize,
    favorites: usize,
    unfiled: usize,
    trash: usize,
    all_folders: Vec<FolderNode>,
    visible_folders: Vec<(FolderNode, bool)>,
    folder_count: usize,
    tags: Vec<TagEntry>,
    touch_ergonomics: bool,
}

impl NavSnapshot {
    fn capture(app: &PaperCraftApp) -> Self {
        let tree = folder_tree(app);
        let folder_count = tree.len();
        let visible_folders = tree
            .iter()
            .filter(|node| !hidden_by_collapsed_ancestor(app, &node.path))
            .map(|node| {
                let collapsed = is_collapsed(app, &node.path);
                (node.clone(), collapsed)
            })
            .collect();
        let notebooks = &app.session.notebooks;
        let tags = library_tags_with_counts(app)
            .into_iter()
            .map(|(name, count)| TagEntry {
                color: app.session.prefs.tag_color(&name),
                name,
                count,
            })
            .collect();
        Self {
            scope: current_scope(app),
            all: notebooks.len(),
            favorites: notebooks.iter().filter(|doc| doc.favorite).count(),
            unfiled: notebooks
                .iter()
                .filter(|doc| doc.folder_path.is_empty())
                .count(),
            trash: app.session.trashed_notebooks.len(),
            all_folders: tree,
            visible_folders,
            folder_count,
            tags,
            touch_ergonomics: app.view.touch_ergonomics_active,
        }
    }
}

/// All tags used by notebooks with how many notebooks carry each, sorted by name.
pub(crate) fn library_tags_with_counts(app: &PaperCraftApp) -> Vec<(String, usize)> {
    let mut tags: Vec<(String, usize)> = Vec::new();
    for doc in &app.session.notebooks {
        for tag in &doc.tags {
            if let Some(entry) = tags
                .iter_mut()
                .find(|(known, _)| known.eq_ignore_ascii_case(tag))
            {
                entry.1 += 1;
            } else {
                tags.push((tag.clone(), 1));
            }
        }
    }
    tags.sort_by_key(|(tag, _)| tag.to_lowercase());
    tags
}

/// Where the navigation is being drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavMode {
    /// Docked sidebar on wide windows: full folder actions and drag-and-drop.
    Sidebar,
    /// "Browse" dropdown on narrow windows: navigation only.
    Popup,
}

/// Draws the docked Library sidebar. Returns its outer rectangle.
pub(crate) fn show_sidebar_panel_in(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    workspace_outer_w: f32,
) -> Rect {
    let frame = egui::Frame::NONE
        .fill(t.toolbar_bg)
        .inner_margin(SIDEBAR_FRAME_MARGIN);
    let rect = crate::fixed_side_panel_with_peer_in(
        ui,
        egui::Panel::left("papercraft_home_library_sidebar")
            .drag_to_open(false)
            .show_separator_line(false),
        SIDEBAR_WIDTH,
        false,
        workspace_outer_w,
        frame,
    )
    .show(ui, |ui| {
        draw_library_nav(app, ui, t, NavMode::Sidebar);
    })
    .response
    .rect;
    crate::paint_sidebar_inner_edge(ui, rect, crate::icons::SidebarEdge::Left, t);
    rect
}

fn current_sidebar_update_notice(app: &PaperCraftApp) -> Option<SidebarUpdateNoticeSpec> {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        let status = app.updater.status().clone();
        sidebar_update_notice_spec(&status)
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    {
        let _ = app;
        None
    }
}

/// Slide-out Library sidebar drawer used on mobile and narrow viewports where the docked
/// left sidebar is hidden. Renders the real `NavMode::Sidebar` navigation with backdrop scrim.
pub(crate) fn show_sidebar_overlay(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    avail_rect: Rect,
    t: &Tokens,
) -> Option<Rect> {
    if !avail_rect.is_finite() || !avail_rect.is_positive() {
        return None;
    }
    if app.view.library_sidebar_drawer_open
        && app.view.active_modal.is_none()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        app.view.library_sidebar_drawer_open = false;
    }
    let open = app.view.library_sidebar_drawer_open;
    let reveal_id = ui.make_persistent_id("papercraft_home_sidebar_overlay_reveal");
    let reveal = crate::motion::panel_reveal_factor(ui.ctx(), reveal_id, open);
    if !open && reveal <= 0.001 {
        return None;
    }
    let content_opacity = crate::motion::panel_content_opacity(reveal);
    let max_overlay_w = (avail_rect.width() - 36.0)
        .max(160.0)
        .min(avail_rect.width());
    let drawer_w = SIDEBAR_WIDTH.min(max_overlay_w).max(1.0);
    let drawer_x = avail_rect.left() - drawer_w * (1.0 - reveal);
    let drawer_rect = Rect::from_min_size(
        pos2(drawer_x, avail_rect.top()),
        Vec2::new(drawer_w, avail_rect.height().max(1.0)),
    );

    let scrim_rect = Rect::from_min_max(
        pos2(
            drawer_rect
                .right()
                .clamp(avail_rect.left(), avail_rect.right()),
            avail_rect.top(),
        ),
        avail_rect.max,
    );
    let scrim_alpha = ((if t.is_dark { 84.0 } else { 44.0 }) * reveal).round() as u8;
    if scrim_rect.width() > 0.5 && scrim_rect.height() > 0.5 {
        let scrim_id = ui.make_persistent_id("papercraft_home_sidebar_scrim");
        egui::Area::new(scrim_id)
            .order(egui::Order::Middle)
            .constrain(false)
            .fade_in(false)
            .interactable(open && app.view.active_modal.is_none())
            .fixed_pos(scrim_rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(scrim_rect);
                let (rect, resp) = ui.allocate_exact_size(scrim_rect.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(scrim_alpha));
                let edge_shadow = t.drawer_edge_shadow(reveal);
                if edge_shadow.color.a() > 0 {
                    ui.painter().add(egui::Shape::Rect(
                        edge_shadow.as_shape(drawer_rect, CornerRadius::ZERO),
                    ));
                }
                if resp.clicked() {
                    app.view.library_sidebar_drawer_open = false;
                }
            });
    }

    let area_id = ui.make_persistent_id("papercraft_home_sidebar_overlay");
    let frame = egui::Frame::NONE
        .fill(t.toolbar_bg)
        .inner_margin(SIDEBAR_FRAME_MARGIN);
    let notice = current_sidebar_update_notice(app);
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .constrain(false)
        .fade_in(false)
        .default_size(drawer_rect.size())
        .interactable(open && app.view.active_modal.is_none())
        .fixed_pos(drawer_rect.min)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(avail_rect);
            let frame_resp = frame.show(ui, |ui| {
                let inner_w = (drawer_w - 28.0).max(1.0);
                let inner_h = (avail_rect.height() - 28.0).max(1.0);
                ui.set_min_size(Vec2::new(inner_w, inner_h));
                ui.set_max_size(Vec2::new(inner_w, inner_h));
                ui.multiply_opacity(content_opacity);
                let navigated =
                    draw_library_nav_with_notice(app, ui, t, NavMode::Sidebar, notice.as_ref());
                if navigated {
                    app.view.library_sidebar_drawer_open = false;
                }
            });
            crate::paint_sidebar_inner_edge(
                ui,
                frame_resp.response.rect,
                crate::icons::SidebarEdge::Left,
                t,
            );
        });

    Some(drawer_rect.intersect(avail_rect))
}

/// Draws the Library navigation (views, folder tree, tags) and applies the
/// resulting actions.
pub(crate) fn draw_library_nav(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    mode: NavMode,
) {
    let notice = current_sidebar_update_notice(app);
    let _ = draw_library_nav_with_notice(app, ui, t, mode, notice.as_ref());
}

#[cfg_attr(any(target_arch = "wasm32", target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarUpdateNoticeKind {
    Available,
    Downloading,
    ReadyToInstall,
}

#[derive(Clone, Debug)]
struct SidebarUpdateNoticeSpec {
    kind: SidebarUpdateNoticeKind,
    title: String,
    subtitle: String,
    badge: String,
    tooltip: String,
    progress_frac: Option<f32>,
    indeterminate: bool,
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn sidebar_update_notice_spec(
    status: &papercraft_updater::UpdateStatus,
) -> Option<SidebarUpdateNoticeSpec> {
    use papercraft_updater::{UpdateStatus, format_bytes};

    match status {
        UpdateStatus::Available(u) => Some(SidebarUpdateNoticeSpec {
            kind: SidebarUpdateNoticeKind::Available,
            title: "Update available".to_string(),
            subtitle: format!("v{} · Click to review & install", u.version),
            badge: format!("v{}", u.version),
            tooltip: format!(
                "PaperCraft v{} is available (current: v{}). Click to review release notes and install, or check Settings -> System anytime.",
                u.version, u.current_version
            ),
            progress_frac: None,
            indeterminate: false,
        }),
        UpdateStatus::Downloading {
            update,
            downloaded_bytes,
            total_bytes,
        } => {
            let is_verifying = *total_bytes > 0 && *downloaded_bytes >= *total_bytes;
            let title = if is_verifying {
                "Verifying update..."
            } else {
                "Downloading update..."
            };
            let (badge, progress_frac, indeterminate, subtitle) = if *total_bytes > 0 {
                let frac = (*downloaded_bytes as f32 / *total_bytes as f32).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u32;
                (
                    format!("{pct}%"),
                    Some(frac),
                    false,
                    format!(
                        "{} / {}",
                        format_bytes(*downloaded_bytes),
                        format_bytes(*total_bytes)
                    ),
                )
            } else {
                (
                    format_bytes(*downloaded_bytes),
                    None,
                    true,
                    format!("v{} · Click for details", update.version),
                )
            };
            Some(SidebarUpdateNoticeSpec {
                kind: SidebarUpdateNoticeKind::Downloading,
                title: title.to_string(),
                subtitle,
                badge,
                tooltip: format!(
                    "Downloading PaperCraft v{}. Click to view progress or cancel.",
                    update.version
                ),
                progress_frac,
                indeterminate,
            })
        }
        UpdateStatus::ReadyToInstall { update, .. } => Some(SidebarUpdateNoticeSpec {
            kind: SidebarUpdateNoticeKind::ReadyToInstall,
            title: "Update ready".to_string(),
            subtitle: format!("Click to restart & install v{}", update.version),
            badge: format!("v{}", update.version),
            tooltip: format!(
                "PaperCraft v{} is verified and ready. Click to save open work and restart.",
                update.version
            ),
            progress_frac: None,
            indeterminate: false,
        }),
        _ => None,
    }
}

fn draw_library_nav_with_notice(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    mode: NavMode,
    notice: Option<&SidebarUpdateNoticeSpec>,
) -> bool {
    let snapshot = NavSnapshot::capture(app);
    let mut actions = Vec::new();
    let show_footer = mode == NavMode::Sidebar;
    let sidebar_notice = if show_footer { notice } else { None };
    let item_gap = ui.spacing().item_spacing.y;
    let notice_h_id = ui.make_persistent_id("papercraft_sidebar_update_notice_h");
    let estimated_notice_h = sidebar_notice.map_or(0.0, |spec| {
        let fallback = if spec.kind == SidebarUpdateNoticeKind::Downloading {
            66.0
        } else {
            54.0
        };
        ui.ctx()
            .data(|d| d.get_temp::<f32>(notice_h_id))
            .unwrap_or(fallback)
    });
    let scroll_id =
        ui.make_persistent_id(("papercraft_library_nav_scroll", mode == NavMode::Popup));
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), scroll_id);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("papercraft_library_nav_scroll", mode == NavMode::Popup))
        .scroll_source(crate::touch_drag::scroll_source(ui, app))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    if let Some(y) = pending_y {
        scroll = scroll.vertical_scroll_offset(y).animated(false);
    }
    let scroll = match mode {
        NavMode::Sidebar => {
            let notice_reserve = if sidebar_notice.is_some() {
                estimated_notice_h + item_gap
            } else {
                0.0
            };
            let max_h = (ui.available_height() - SIDEBAR_FOOTER_HEIGHT - item_gap - notice_reserve)
                .max(60.0);
            scroll.auto_shrink([false, false]).max_height(max_h)
        }
        NavMode::Popup => scroll.auto_shrink([false, true]).max_height(
            440.0_f32.min((crate::safe_viewport_rect(app, ui.ctx()).height() - 80.0).max(160.0)),
        ),
    };
    let mut passive_bg_ids = Vec::new();
    let scroll_out = scroll.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = if mode == NavMode::Sidebar { 4.0 } else { 2.0 };
        draw_library_views(ui, &snapshot, mode, t, &mut actions);
        sidebar_hairline_divider(ui, 6.0, t);
        draw_folder_section(ui, &snapshot, mode, t, &mut actions, &mut passive_bg_ids);
        if !snapshot.tags.is_empty() {
            sidebar_hairline_divider(ui, 6.0, t);
            draw_tag_section(ui, &snapshot, mode, t, &mut actions, &mut passive_bg_ids);
        }
        ui.add_space(10.0);
        if mode == NavMode::Sidebar {
            let can_add = snapshot.folder_count < MAX_LIBRARY_FOLDERS;
            let rem_h = ui.available_height().max(24.0);
            let (_, bg_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(1.0), rem_h),
                Sense::click(),
            );
            passive_bg_ids.push(bg_resp.id);
            let menu_w = 220.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
            egui::Popup::context_menu(&bg_resp)
                .width(menu_w)
                .show(|ui| {
                    if menu_item(ui, Icon::FolderPlus, "New Folder...", can_add, false, t).clicked()
                    {
                        actions.push(LibraryAction::NewFolder {
                            parent: String::new(),
                            move_notebook: None,
                        });
                        ui.close();
                    }
                });
        }
    });
    app.view.first_access_bg_widget_ids.extend(passive_bg_ids);
    app.view
        .first_access_scroll_widget_ids
        .extend(crate::scrollbar::vertical_scroll_passive_ids(scroll_out.id));
    if scroll_out.inner_rect.width() >= 24.0 {
        let interactive = app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
        match mode {
            NavMode::Sidebar => {
                let rail_right = scroll_out.inner_rect.right() + 12.0;
                let rail_top = scroll_out.inner_rect.top() + 2.0;
                let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
                let rail_rect = Rect::from_min_max(
                    pos2(rail_right - 18.0, rail_top),
                    pos2(rail_right, rail_bottom),
                );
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
            NavMode::Popup => {
                let rail_right = scroll_out.inner_rect.right() + 4.0;
                let rail_top = scroll_out.inner_rect.top() + 2.0;
                let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
                let rail_rect = Rect::from_min_max(
                    pos2(rail_right - 12.0, rail_top),
                    pos2(rail_right, rail_bottom),
                );
                crate::scrollbar::attach_vertical_slim(
                    ui,
                    app,
                    &scroll_out,
                    rail_rect,
                    1.5,
                    interactive,
                    t,
                );
            }
        }
    }
    let navigated = actions
        .iter()
        .any(|action| matches!(action, LibraryAction::Navigate(_)));
    for action in actions {
        apply_library_action(app, action);
    }
    if show_footer {
        if let Some(spec) = sidebar_notice {
            let modal_open = app.view.active_modal == Some(ActiveModal::AppUpdate);
            let (clicked, rect) = draw_sidebar_update_notice(ui, spec, modal_open, t);
            ui.ctx()
                .data_mut(|d| d.insert_temp(notice_h_id, rect.height()));
            if clicked {
                modal::open(app, ActiveModal::AppUpdate);
            }
        }
        match draw_sidebar_footer(ui, t) {
            SidebarFooterLink::Website => {
                crate::open_external_url(app, ui.ctx(), crate::WEBSITE_URL);
            }
            SidebarFooterLink::Community => {
                crate::open_external_url(app, ui.ctx(), crate::COMMUNITY_URL);
            }
            SidebarFooterLink::None => {}
        }
    }
    navigated
}

fn draw_sidebar_update_notice(
    ui: &mut egui::Ui,
    spec: &SidebarUpdateNoticeSpec,
    active: bool,
    t: &Tokens,
) -> (bool, Rect) {
    let notice_id = ui.make_persistent_id("papercraft_sidebar_update_notice");
    let was_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(notice_id.with("prev_hov")))
        .unwrap_or(false);
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), notice_id.with("hov"), was_hovered || active);

    let (base_fill, base_border, icon, accent_fg, title_fg) = match spec.kind {
        SidebarUpdateNoticeKind::Available | SidebarUpdateNoticeKind::Downloading => {
            (t.accent_soft, t.accent, Icon::MoveDown, t.accent, t.text)
        }
        SidebarUpdateNoticeKind::ReadyToInstall => (
            t.success_bg,
            t.success_border,
            Icon::CheckCircle,
            t.success_fg,
            t.success_fg,
        ),
    };
    let fill = crate::motion::lerp_color(base_fill, t.panel_bg, hover_t * 0.22);
    let border = crate::motion::lerp_color(base_border, accent_fg, hover_t.max(0.2));

    let frame_resp = egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.5), Sense::hover());
                paint_icon(ui.painter(), ir, icon, accent_fg);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(crate::theme::ui_label_strong(&spec.badge, 10.5, accent_fg));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&spec.title)
                                    .size(11.5)
                                    .strong()
                                    .color(title_fg),
                            )
                            .truncate(),
                        );
                    });
                });
            });
            if spec.progress_frac.is_some() || spec.indeterminate {
                ui.add_space(1.0);
                draw_sidebar_update_progress(ui, spec.progress_frac, spec.indeterminate, t);
                ui.add_space(1.0);
            }
            ui.add(
                egui::Label::new(RichText::new(&spec.subtitle).size(10.5).color(t.text_muted))
                    .truncate(),
            );
        });

    let rect = frame_resp.response.rect;
    let resp = ui
        .interact(rect, notice_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&spec.tooltip);
    ui.ctx()
        .data_mut(|d| d.insert_temp(notice_id.with("prev_hov"), resp.hovered()));
    (resp.clicked(), rect)
}

fn draw_sidebar_update_progress(
    ui: &mut egui::Ui,
    progress_frac: Option<f32>,
    indeterminate: bool,
    t: &Tokens,
) {
    let track_h = 4.0_f32;
    let radius = 2_u8;
    let (bar_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), track_h), Sense::hover());
    if !ui.is_rect_visible(bar_rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(bar_rect, CornerRadius::same(radius), t.panel_bg);
    if let Some(frac) = progress_frac {
        let fill_w = bar_rect.width() * frac.clamp(0.0, 1.0);
        if fill_w > 0.5 {
            p.rect_filled(
                Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, track_h)),
                CornerRadius::same(radius),
                t.accent,
            );
        }
    } else if indeterminate {
        let time_s = ui.ctx().input(|i| i.time);
        let seg_w = (bar_rect.width() * 0.30).max(18.0).min(bar_rect.width());
        let travel = bar_rect.width() + seg_w;
        let phase = ((time_s * 0.85) % 1.0) as f32;
        let left = bar_rect.left() - seg_w + travel * phase;
        let seg_rect = Rect::from_min_size(pos2(left, bar_rect.top()), Vec2::new(seg_w, track_h));
        p.with_clip_rect(bar_rect)
            .rect_filled(seg_rect, CornerRadius::same(radius), t.accent);
        ui.ctx().request_repaint();
    }
}

fn draw_sidebar_footer(ui: &mut egui::Ui, t: &Tokens) -> SidebarFooterLink {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), SIDEBAR_FOOTER_HEIGHT),
        Sense::hover(),
    );
    let row_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + 6.0), rect.right_bottom());
    // All footer items share one optical center. Galleys have different ascender/descender
    // boxes per font size, so centering each by its own box leaves the text and icons visibly
    // at different heights; anchoring every item by its ink bounds fixes that.
    let center_y = row_rect.center().y;
    // Icons are snapped onto physical pixels by `paint_icon`; use that exact snapped center
    // for the text too so fractional DPI/zoom scales cannot leave a subpixel height gap.
    let snapped_center_y = snap_icon_rect_to_pixels(
        Rect::from_center_size(pos2(0.0, center_y), Vec2::splat(SIDEBAR_FOOTER_ICON_DIM)),
        ui.painter().pixels_per_point(),
    )
    .map_or(center_y, |placement| placement.paint_rect.center().y);
    let version_text = crate::display_version_label();
    let version_color = t.text_muted.gamma_multiply(0.75);
    let version_galley =
        ui.painter()
            .layout_no_wrap(version_text, FontId::proportional(10.5), version_color);
    let version_size = version_galley.size();
    let version_pos = pos2(
        row_rect.right() - version_size.x,
        snapped_center_y - version_galley.mesh_bounds.center().y,
    );
    let version_rect = Rect::from_min_size(version_pos, version_size);
    ui.interact(
        version_rect,
        ui.make_persistent_id("papercraft_home_sidebar_version_info"),
        Sense::hover(),
    )
    .on_hover_text(crate::display_version_tooltip());

    let icon_dim = SIDEBAR_FOOTER_ICON_DIM;
    let icon_gap = SIDEBAR_FOOTER_ICON_GAP;
    let social_gap = SIDEBAR_FOOTER_SOCIAL_GAP;
    let label_galley = ui.painter().layout_no_wrap(
        "papercraft.ink".to_string(),
        FontId::proportional(11.0),
        t.text_muted,
    );
    let full_website_w = icon_dim + icon_gap + label_galley.size().x;
    let available_w = (version_pos.x - 8.0 - row_rect.left()).max(icon_dim);
    // Keep the website link intact; only show the community icon when both fit
    // comfortably before the version label.
    let show_community = available_w >= full_website_w + social_gap + icon_dim;
    let website_w = if show_community {
        full_website_w
    } else {
        full_website_w.min(available_w)
    };
    let website_rect =
        Rect::from_min_size(row_rect.left_top(), Vec2::new(website_w, row_rect.height()));
    let website_resp = ui
        .interact(
            website_rect,
            ui.make_persistent_id("papercraft_home_sidebar_website_link"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("Open PaperCraft website\n{}", crate::WEBSITE_URL));

    let community_rect = Rect::from_center_size(
        pos2(
            website_rect.right() + social_gap + icon_dim * 0.5,
            snapped_center_y,
        ),
        Vec2::splat(icon_dim),
    );
    let community_resp = if show_community {
        Some(
            ui.interact(
                community_rect,
                ui.make_persistent_id("papercraft_home_sidebar_community_link"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Join the PaperCraft community\n{}",
                crate::COMMUNITY_URL
            )),
        )
    } else {
        None
    };

    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            website_resp.id.with("hov"),
            website_resp.hovered(),
        );
        let fg = crate::motion::lerp_color(t.text_muted.gamma_multiply(0.82), t.text, hover_t);
        let p = ui.painter();
        p.hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, t.border.gamma_multiply(0.5)),
        );
        p.galley(version_pos, version_galley, version_color);

        let icon_rect = Rect::from_center_size(
            pos2(website_rect.left() + icon_dim * 0.5, snapped_center_y),
            Vec2::splat(icon_dim),
        );
        paint_icon(p, icon_rect, Icon::Globe, fg);
        let text_x = icon_rect.right() + icon_gap;
        let text_y = snapped_center_y - label_galley.mesh_bounds.center().y;
        let label_w = label_galley.size().x;
        let label_h = label_galley.size().y;
        if text_x + label_w <= website_rect.right() + 0.5 {
            p.galley_with_override_text_color(pos2(text_x, text_y), label_galley, fg);
            if hover_t > 0.05 {
                p.hline(
                    text_x..=(text_x + label_w),
                    text_y + label_h - 1.0,
                    Stroke::new(1.0, fg.gamma_multiply(hover_t * 0.85)),
                );
            }
        }

        if let Some(resp) = community_resp.as_ref() {
            let community_hover =
                crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
            let community_fg = crate::motion::lerp_color(
                t.text_muted.gamma_multiply(0.82),
                t.text,
                community_hover,
            );
            paint_icon(p, community_rect, Icon::Community, community_fg);
        }
    }

    if website_resp.clicked() {
        SidebarFooterLink::Website
    } else if community_resp.as_ref().is_some_and(egui::Response::clicked) {
        SidebarFooterLink::Community
    } else {
        SidebarFooterLink::None
    }
}

struct PrimaryNavEntry<'a> {
    scope: LibraryScope,
    icon: Icon,
    label: &'a str,
    count: usize,
    tooltip: &'a str,
    drop: DropKind,
}

fn draw_primary_nav_entry(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    mode: NavMode,
    entry: PrimaryNavEntry<'_>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let spec = NavRowSpec {
        id: ui.scope_id().with(("nav_view", entry.label)),
        tier: NavRowTier::Primary,
        mode,
        icon: entry.icon,
        label: entry.label,
        count: Some(entry.count),
        depth: 0,
        selected: snap.scope == entry.scope,
        expander: Expander::None,
        menu_tooltip: None,
        drop: entry.drop,
        muted: false,
        item_color: None,
        tint_icon_at_rest: false,
        touch_ergonomics: snap.touch_ergonomics,
    };
    let resp = nav_row(ui, &spec, t);
    if let Some(index) = resp.dropped {
        actions.push(match entry.scope {
            LibraryScope::Favorites => LibraryAction::FavoriteNotebook(index),
            LibraryScope::Trash => LibraryAction::TrashNotebook(index),
            _ => LibraryAction::MoveNotebook {
                index,
                folder: String::new(),
            },
        });
    }
    if resp.row.on_hover_text(entry.tooltip).clicked() {
        actions.push(LibraryAction::Navigate(entry.scope));
        if mode == NavMode::Popup {
            ui.close();
        }
    }
}

fn draw_library_views(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    mode: NavMode,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let drop = if mode == NavMode::Sidebar {
        DropKind::Accept
    } else {
        DropKind::None
    };
    if mode == NavMode::Sidebar {
        sidebar_primary_heading(ui, "Library", t);
        ui.add_space(6.0);
    } else {
        let _ = section_header(ui, "LIBRARY", t);
    }
    let primary_entries = [
        PrimaryNavEntry {
            scope: LibraryScope::All,
            icon: Icon::Library,
            label: "Library",
            count: snap.all,
            tooltip: "Browse your folders and root notebooks",
            drop: DropKind::None,
        },
        PrimaryNavEntry {
            scope: LibraryScope::Favorites,
            icon: Icon::Star,
            label: "Favorites",
            count: snap.favorites,
            tooltip: "Starred notebooks. Drop a notebook here to star it.",
            drop,
        },
        PrimaryNavEntry {
            scope: LibraryScope::Unfiled,
            icon: Icon::Inbox,
            label: "Unfiled",
            count: snap.unfiled,
            tooltip: "Notebooks that are not in any folder. Drop a notebook here to take it out of its folder.",
            drop,
        },
    ];
    for entry in primary_entries {
        draw_primary_nav_entry(ui, snap, mode, entry, t, actions);
    }
    sidebar_hairline_divider(ui, 4.0, t);
    draw_primary_nav_entry(
        ui,
        snap,
        mode,
        PrimaryNavEntry {
            scope: LibraryScope::Trash,
            icon: Icon::Trash,
            label: "Trash",
            count: snap.trash,
            tooltip: "Deleted notebooks, kept for 30 days. Drop a notebook here to delete it.",
            drop,
        },
        t,
        actions,
    );
}

fn draw_folder_section(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    mode: NavMode,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
    passive_bg_ids: &mut Vec<egui::Id>,
) {
    let can_add = snap.folder_count < MAX_LIBRARY_FOLDERS;
    let sidebar = mode == NavMode::Sidebar;
    let header_resp = section_header(ui, "Folders", t);
    passive_bg_ids.push(header_resp.id);
    let menu_w = 220.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
    if sidebar {
        egui::Popup::context_menu(&header_resp)
            .width(menu_w)
            .show(|ui| {
                if menu_item(ui, Icon::FolderPlus, "New Folder...", can_add, false, t).clicked() {
                    actions.push(LibraryAction::NewFolder {
                        parent: String::new(),
                        move_notebook: None,
                    });
                    ui.close();
                }
            });
    }
    if snap.visible_folders.is_empty() {
        let empty_resp = ui
            .scope(|ui| {
                ui.set_max_width((ui.available_width() - 10.0).max(40.0));
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Group notebooks into folders to keep classes, projects, and journals apart.",
                            )
                            .size(11.5)
                            .color(t.text_muted),
                        )
                        .wrap()
                        .sense(Sense::click()),
                    )
                })
                .inner
            })
            .inner;
        passive_bg_ids.push(empty_resp.id);
        if sidebar {
            egui::Popup::context_menu(&empty_resp)
                .width(menu_w)
                .show(|ui| {
                    if menu_item(ui, Icon::FolderPlus, "New Folder...", can_add, false, t).clicked()
                    {
                        actions.push(LibraryAction::NewFolder {
                            parent: String::new(),
                            move_notebook: None,
                        });
                        ui.close();
                    }
                });
        }
        ui.add_space(4.0);
    }
    for (node, collapsed) in &snap.visible_folders {
        draw_folder_row(ui, snap, node, *collapsed, mode, t, actions);
    }
}

fn folder_nav_icon(mode: NavMode, selected: bool) -> Icon {
    match (mode, selected) {
        (NavMode::Sidebar, true) => Icon::FolderSidebarOpen,
        (NavMode::Sidebar, false) => Icon::FolderSidebar,
        (NavMode::Popup, true) => Icon::FolderOpen,
        (NavMode::Popup, false) => Icon::Folder,
    }
}

fn draw_folder_row(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    node: &FolderNode,
    collapsed: bool,
    mode: NavMode,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let selected =
        matches!(&snap.scope, LibraryScope::Folder(open) if open.eq_ignore_ascii_case(&node.path));
    let expander = match (node.subfolders > 0, collapsed) {
        (false, _) => Expander::Leaf,
        (true, true) => Expander::Collapsed,
        (true, false) => Expander::Expanded,
    };
    let sidebar = mode == NavMode::Sidebar;
    let spec = NavRowSpec {
        id: ui.scope_id().with(("nav_folder", node.path.to_lowercase())),
        tier: NavRowTier::Tree,
        mode,
        icon: folder_nav_icon(mode, selected),
        label: node.name(),
        count: Some(node.total_notebooks),
        depth: node.depth,
        selected,
        expander,
        menu_tooltip: sidebar.then_some("Folder actions"),
        drop: if sidebar {
            DropKind::Accept
        } else {
            DropKind::None
        },
        muted: false,
        item_color: node.color,
        tint_icon_at_rest: true,
        touch_ergonomics: snap.touch_ergonomics,
    };
    let resp = nav_row(ui, &spec, t);
    let can_add = snap.folder_count < MAX_LIBRARY_FOLDERS;
    if resp.chevron_clicked {
        actions.push(LibraryAction::ToggleCollapse(node.path.clone()));
    }
    if let Some(index) = resp.dropped {
        actions.push(LibraryAction::MoveNotebook {
            index,
            folder: node.path.clone(),
        });
    }
    let menu_w = 252.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
    if let Some(more) = &resp.more {
        egui::Popup::menu(more)
            .width(menu_w)
            .show(|ui| folder_menu_contents(ui, node, &snap.all_folders, can_add, t, actions));
    }
    if sidebar {
        egui::Popup::context_menu(&resp.row)
            .width(menu_w)
            .show(|ui| folder_menu_contents(ui, node, &snap.all_folders, can_add, t, actions));
    }
    let more_clicked = resp.more.as_ref().is_some_and(egui::Response::clicked);
    if !resp.chevron_clicked
        && !more_clicked
        && resp
            .row
            .on_hover_text(format!(
                "{}\n{}",
                display_folder_path(&node.path),
                node.summary()
            ))
            .clicked()
    {
        actions.push(LibraryAction::Navigate(LibraryScope::Folder(
            node.path.clone(),
        )));
        if mode == NavMode::Popup {
            ui.close();
        }
    }
}

fn draw_tag_section(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    mode: NavMode,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
    passive_bg_ids: &mut Vec<egui::Id>,
) {
    let header_resp = section_header(ui, "Tags", t);
    passive_bg_ids.push(header_resp.id);
    for entry in &snap.tags {
        draw_tag_row(ui, snap, entry, mode, t, actions);
    }
}

fn draw_tag_row(
    ui: &mut egui::Ui,
    snap: &NavSnapshot,
    entry: &TagEntry,
    mode: NavMode,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let selected =
        matches!(&snap.scope, LibraryScope::Tag(open) if open.eq_ignore_ascii_case(&entry.name));
    let sidebar = mode == NavMode::Sidebar;
    let spec = NavRowSpec {
        id: ui.scope_id().with(("nav_tag", entry.name.to_lowercase())),
        tier: NavRowTier::Tree,
        mode,
        icon: Icon::Tag,
        label: &entry.name,
        count: Some(entry.count),
        depth: 0,
        selected,
        expander: Expander::None,
        menu_tooltip: sidebar.then_some("Tag actions"),
        drop: DropKind::None,
        muted: false,
        item_color: entry.color,
        tint_icon_at_rest: false,
        touch_ergonomics: snap.touch_ergonomics,
    };
    let resp = nav_row(ui, &spec, t);
    let menu_w = 252.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
    if let Some(more) = &resp.more {
        egui::Popup::menu(more)
            .width(menu_w)
            .show(|ui| tag_menu_contents(ui, &entry.name, entry.color, t, actions));
    }
    if sidebar {
        egui::Popup::context_menu(&resp.row)
            .width(menu_w)
            .show(|ui| tag_menu_contents(ui, &entry.name, entry.color, t, actions));
    }
    let more_clicked = resp.more.as_ref().is_some_and(egui::Response::clicked);
    if !more_clicked
        && resp
            .row
            .on_hover_text(format!("Show notebooks tagged #{}", entry.name))
            .clicked()
    {
        actions.push(LibraryAction::Navigate(LibraryScope::Tag(
            entry.name.clone(),
        )));
        if mode == NavMode::Popup {
            ui.close();
        }
    }
}

/// Narrow-window replacement for the sidebar: a pill button showing the open place
/// with a vendored chevron SVG that drops down the full Library navigation.
#[cfg(test)]
pub(crate) fn draw_browse_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let scope = current_scope(app);
    let raw_title = scope.title();
    let short_title = if ui.available_width() < 260.0 && raw_title.chars().count() > 14 {
        format!("{}…", raw_title.chars().take(14).collect::<String>())
    } else {
        raw_title
    };
    let h = 30.0_f32;
    let icon_sz = 14.5_f32;
    let chevron_sz = 12.5_f32;
    let pad_l = 10.0_f32;
    let gap = 5.5_f32;
    let pad_r = 9.0_f32;
    let galley = crate::theme::layout_button_label(ui.painter(), &short_title, 12.5, t.accent);
    let width = (pad_l + icon_sz + gap + galley.size().x + gap + chevron_sz + pad_r).ceil();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            resp.is_pointer_button_down_on(),
        );
        let mut fill = crate::motion::lerp_color(
            t.accent_soft,
            crate::motion::lerp_color(t.accent_soft, t.accent, 0.10),
            hov_t,
        );
        if press_t > 0.001 {
            fill = crate::motion::lerp_color(fill, t.accent.gamma_multiply(0.18), press_t * 0.45);
        }
        let draw_rect = rect.shrink(0.45 * press_t);
        let elev_scale = (1.0 - press_t * 0.85).clamp(0.0, 1.0);
        crate::squircle::paint_squircle_surface(
            p,
            draw_rect,
            crate::squircle::SquircleSurface {
                fill,
                stroke: Stroke::new(1.0, t.accent),
                corner_radius: 9,
                shadow: (elev_scale > 0.02).then(|| t.button_shadow(elev_scale)),
            },
        );
        let icon_rect = Rect::from_center_size(
            pos2(
                draw_rect.left() + pad_l + icon_sz * 0.5,
                draw_rect.center().y,
            ),
            Vec2::splat(icon_sz),
        );
        paint_icon(p, icon_rect, scope.icon(), t.accent_icon_fg());
        p.galley(
            egui::emath::GuiRounding::round_ui(pos2(
                icon_rect.right() + gap,
                draw_rect.center().y - galley.size().y * 0.5,
            )),
            galley,
            t.accent,
        );
        let chevron_rect = Rect::from_center_size(
            pos2(
                draw_rect.right() - pad_r - chevron_sz * 0.5,
                draw_rect.center().y,
            ),
            Vec2::splat(chevron_sz),
        );
        paint_icon(p, chevron_rect, Icon::ChevronDown, t.accent_icon_fg());
    }
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Browse folders, favorites, tags, and Trash");
    let popup_w = crate::home::clamped_home_popup_width(
        app,
        ui.ctx(),
        SIDEBAR_WIDTH,
        app.session.prefs.toolbar_position.is_vertical(),
    );
    egui::Popup::menu(&resp)
        .width(popup_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_library_nav(app, ui, t, NavMode::Popup);
        });
}

// ---------------------------------------------------------------------------
// Breadcrumb & subfolder tiles
// ---------------------------------------------------------------------------

const BREADCRUMB_ROW_HEIGHT: f32 = 24.0;
const BREADCRUMB_TOUCH_ROW_HEIGHT: f32 = 30.0;
const BREADCRUMB_MIN_PARENT_W: f32 = 56.0;
const BREADCRUMB_MIN_CURRENT_W: f32 = 72.0;
const BREADCRUMB_COMPACT_PARENT_W: f32 = 44.0;
const BREADCRUMB_COMPACT_CURRENT_W: f32 = 60.0;
const BREADCRUMB_POPUP_MIN_W: f32 = 180.0;
const BREADCRUMB_POPUP_MAX_W: f32 = 248.0;
const BREADCRUMB_POPUP_MAX_H: f32 = 260.0;

/// Inputs needed to render the Library hierarchy breadcrumb trail.
pub(crate) struct BreadcrumbContext<'a> {
    pub(crate) scope: &'a LibraryScope,
    pub(crate) tree: &'a [FolderNode],
    pub(crate) touch_ergonomics: bool,
    pub(crate) popup_max_width: f32,
}

#[derive(Clone, Copy, Debug)]
struct BreadcrumbMetrics {
    row_h: f32,
    font_size: f32,
    crumb_hpad: f32,
    up_btn_w: f32,
    up_gap: f32,
    ellipsis_w: f32,
    sep_w: f32,
    sep_interactive_w: f32,
    chevron_extra_w: f32,
    item_gap: f32,
    popup_row_h: f32,
}

impl BreadcrumbMetrics {
    fn for_touch(touch: bool) -> Self {
        if touch {
            Self {
                row_h: BREADCRUMB_TOUCH_ROW_HEIGHT,
                font_size: 12.5,
                crumb_hpad: 6.0,
                up_btn_w: 30.0,
                up_gap: 4.0,
                ellipsis_w: 30.0,
                sep_w: 14.0,
                sep_interactive_w: 14.0,
                chevron_extra_w: 16.0,
                item_gap: 1.0,
                popup_row_h: 36.0,
            }
        } else {
            Self {
                row_h: BREADCRUMB_ROW_HEIGHT,
                font_size: 12.0,
                crumb_hpad: 5.0,
                up_btn_w: 24.0,
                up_gap: 3.0,
                ellipsis_w: 24.0,
                sep_w: 14.0,
                sep_interactive_w: 18.0,
                chevron_extra_w: 15.0,
                item_gap: 1.0,
                popup_row_h: 30.0,
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BreadcrumbEntry {
    label: String,
    scope: LibraryScope,
    /// Folder path (`Some("")` for Library root, `Some("Math/Calculus")` for folders, `None` for special views).
    folder_path: Option<String>,
    /// `true` when at least one sibling folder exists under the same parent.
    has_siblings: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct VisibleCrumbSlot {
    entry_index: usize,
    max_text_w: f32,
    truncated: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct BreadcrumbPlan {
    leading: Vec<VisibleCrumbSlot>,
    hidden: Vec<usize>,
    trailing: Vec<VisibleCrumbSlot>,
}

/// Returns all sibling folders sharing the same parent as `folder_path` (including itself).
fn sibling_folders_for(tree: &[FolderNode], folder_path: &str) -> Vec<FolderNode> {
    if folder_path.is_empty() {
        return Vec::new();
    }
    subfolders_of(tree, folder_parent(folder_path))
}

/// Immediate parent scope and human-readable label for 1-tap upward navigation.
fn parent_scope_for(scope: &LibraryScope) -> Option<(LibraryScope, String)> {
    match scope {
        LibraryScope::All => None,
        LibraryScope::Folder(path) => {
            let parent = folder_parent(path);
            if parent.is_empty() {
                Some((LibraryScope::All, "Library".to_string()))
            } else {
                Some((
                    LibraryScope::Folder(parent.to_string()),
                    folder_leaf(parent).to_string(),
                ))
            }
        }
        LibraryScope::Favorites
        | LibraryScope::Unfiled
        | LibraryScope::Trash
        | LibraryScope::Tag(_) => Some((LibraryScope::All, "Library".to_string())),
    }
}

fn build_breadcrumb_entries(scope: &LibraryScope, tree: &[FolderNode]) -> Vec<BreadcrumbEntry> {
    match scope {
        LibraryScope::All => vec![BreadcrumbEntry {
            label: "Library".to_string(),
            scope: LibraryScope::All,
            folder_path: Some(String::new()),
            has_siblings: false,
        }],
        LibraryScope::Folder(path) => {
            let mut entries = vec![BreadcrumbEntry {
                label: "Library".to_string(),
                scope: LibraryScope::All,
                folder_path: Some(String::new()),
                has_siblings: false,
            }];
            let mut prefix = String::new();
            for segment in path.split('/').filter(|seg| !seg.is_empty()) {
                prefix = join_folder(&prefix, segment);
                let has_siblings = sibling_folders_for(tree, &prefix).len() > 1;
                entries.push(BreadcrumbEntry {
                    label: segment.to_string(),
                    scope: LibraryScope::Folder(prefix.clone()),
                    folder_path: Some(prefix.clone()),
                    has_siblings,
                });
            }
            entries
        }
        LibraryScope::Favorites
        | LibraryScope::Unfiled
        | LibraryScope::Trash
        | LibraryScope::Tag(_) => vec![
            BreadcrumbEntry {
                label: "Library".to_string(),
                scope: LibraryScope::All,
                folder_path: Some(String::new()),
                has_siblings: false,
            },
            BreadcrumbEntry {
                label: scope.title(),
                scope: scope.clone(),
                folder_path: None,
                has_siblings: false,
            },
        ],
    }
}

fn separator_is_interactive(entries: &[BreadcrumbEntry], target_idx: usize, touch: bool) -> bool {
    !touch
        && target_idx + 1 < entries.len()
        && entries.get(target_idx).is_some_and(|e| e.has_siblings)
}

fn separator_width(
    entries: &[BreadcrumbEntry],
    target_idx: usize,
    m: BreadcrumbMetrics,
    touch: bool,
) -> f32 {
    if separator_is_interactive(entries, target_idx, touch) {
        m.sep_interactive_w
    } else {
        m.sep_w
    }
}

fn crumb_overhead(entries: &[BreadcrumbEntry], entry_idx: usize, m: BreadcrumbMetrics) -> f32 {
    let is_last = entry_idx + 1 == entries.len();
    let has_siblings = entries.get(entry_idx).is_some_and(|e| e.has_siblings);
    let base = if is_last && !has_siblings {
        m.crumb_hpad
    } else {
        m.crumb_hpad * 2.0
    };
    if is_last && has_siblings {
        base + m.chevron_extra_w
    } else {
        base
    }
}

fn make_crumb_slot(
    natural_widths: &[f32],
    entry_index: usize,
    max_text_w: f32,
) -> VisibleCrumbSlot {
    let nat = natural_widths.get(entry_index).copied().unwrap_or(0.0);
    let safe_max = max_text_w.max(16.0);
    VisibleCrumbSlot {
        entry_index,
        max_text_w: safe_max.min(nat.max(16.0)),
        truncated: safe_max + 0.5 < nat,
    }
}

/// Splits `budget` between parent and current labels without wasting slack on a shorter label.
fn allocate_two_segment_widths(
    parent_nat: f32,
    current_nat: f32,
    budget: f32,
    min_parent: f32,
    min_current: f32,
) -> (f32, f32) {
    let safe_budget = if budget.is_finite() {
        budget.max(32.0)
    } else {
        160.0
    };
    if parent_nat + current_nat <= safe_budget {
        return (parent_nat, current_nat);
    }
    let parent_share = safe_budget * 0.42;
    let current_share = safe_budget - parent_share;
    if parent_nat <= parent_share {
        let cur = (safe_budget - parent_nat).min(current_nat).max(16.0);
        return (parent_nat, cur);
    }
    if current_nat <= current_share {
        let par = (safe_budget - current_nat).min(parent_nat).max(16.0);
        return (par, current_nat);
    }
    let cur_floor = min_current.min(safe_budget * 0.65);
    let par_floor = min_parent.min(safe_budget * 0.35);
    let cur_ceil = (safe_budget - par_floor).max(cur_floor);
    let cur = current_share.clamp(cur_floor, cur_ceil);
    let par = (safe_budget - cur).max(16.0);
    (par, cur)
}

fn full_trail_width(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    m: BreadcrumbMetrics,
    touch: bool,
) -> f32 {
    let mut total = 0.0_f32;
    let mut widgets = 0usize;
    for idx in 0..entries.len() {
        if idx > 0 {
            total += separator_width(entries, idx, m, touch);
            widgets += 1;
        }
        let nat = natural_widths.get(idx).copied().unwrap_or(0.0);
        total += nat + crumb_overhead(entries, idx, m);
        widgets += 1;
    }
    total + m.item_gap * widgets.saturating_sub(1) as f32
}

fn collapsed_with_root_width(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    tail_start: usize,
    m: BreadcrumbMetrics,
    touch: bool,
) -> f32 {
    let root_w = natural_widths.first().copied().unwrap_or(0.0) + crumb_overhead(entries, 0, m);
    let mut total = root_w + m.sep_w + m.ellipsis_w;
    let mut widgets = 3usize;
    for idx in tail_start..entries.len() {
        total += separator_width(entries, idx, m, touch);
        total += natural_widths.get(idx).copied().unwrap_or(0.0) + crumb_overhead(entries, idx, m);
        widgets += 2;
    }
    total + m.item_gap * widgets.saturating_sub(1) as f32
}

fn plan_two_entry_breadcrumb(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    trail_budget: f32,
    m: BreadcrumbMetrics,
    touch: bool,
) -> BreadcrumbPlan {
    let overhead = crumb_overhead(entries, 0, m)
        + separator_width(entries, 1, m, touch)
        + crumb_overhead(entries, 1, m)
        + m.item_gap * 2.0;
    let text_budget = (trail_budget - overhead).max(32.0);
    let root_nat = natural_widths.first().copied().unwrap_or(40.0);
    let cur_nat = natural_widths.get(1).copied().unwrap_or(40.0);
    let (root_w, cur_w) = if text_budget >= root_nat + BREADCRUMB_COMPACT_CURRENT_W {
        (root_nat, (text_budget - root_nat).min(cur_nat).max(16.0))
    } else {
        allocate_two_segment_widths(
            root_nat,
            cur_nat,
            text_budget,
            36.0,
            BREADCRUMB_COMPACT_CURRENT_W,
        )
    };
    BreadcrumbPlan {
        leading: vec![
            make_crumb_slot(natural_widths, 0, root_w),
            make_crumb_slot(natural_widths, 1, cur_w),
        ],
        hidden: Vec::new(),
        trailing: Vec::new(),
    }
}

fn plan_three_entry_with_root(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    trail_budget: f32,
    m: BreadcrumbMetrics,
    touch: bool,
) -> Option<BreadcrumbPlan> {
    let root_nat = natural_widths.first().copied().unwrap_or(40.0);
    let par_nat = natural_widths.get(1).copied().unwrap_or(40.0);
    let cur_nat = natural_widths.get(2).copied().unwrap_or(40.0);
    let overhead = root_nat
        + crumb_overhead(entries, 0, m)
        + separator_width(entries, 1, m, touch)
        + crumb_overhead(entries, 1, m)
        + separator_width(entries, 2, m, touch)
        + crumb_overhead(entries, 2, m)
        + m.item_gap * 4.0;
    let rem = trail_budget - overhead;
    let min_needed = par_nat.min(BREADCRUMB_MIN_PARENT_W) + cur_nat.min(BREADCRUMB_MIN_CURRENT_W);
    if rem < min_needed {
        return None;
    }
    let (par_w, cur_w) = allocate_two_segment_widths(
        par_nat,
        cur_nat,
        rem,
        BREADCRUMB_MIN_PARENT_W,
        BREADCRUMB_MIN_CURRENT_W,
    );
    Some(BreadcrumbPlan {
        leading: vec![
            make_crumb_slot(natural_widths, 0, root_nat),
            make_crumb_slot(natural_widths, 1, par_w),
            make_crumb_slot(natural_widths, 2, cur_w),
        ],
        hidden: Vec::new(),
        trailing: Vec::new(),
    })
}

fn plan_deep_breadcrumb_with_root(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    trail_budget: f32,
    m: BreadcrumbMetrics,
    touch: bool,
) -> Option<BreadcrumbPlan> {
    let n = entries.len();
    let root_nat = natural_widths.first().copied().unwrap_or(40.0);
    for tail_start in 2..=(n - 2) {
        if collapsed_with_root_width(entries, natural_widths, tail_start, m, touch) <= trail_budget
        {
            let trailing = (tail_start..n)
                .map(|idx| {
                    let nat = natural_widths.get(idx).copied().unwrap_or(0.0);
                    make_crumb_slot(natural_widths, idx, nat)
                })
                .collect();
            return Some(BreadcrumbPlan {
                leading: vec![make_crumb_slot(natural_widths, 0, root_nat)],
                hidden: (1..tail_start).collect(),
                trailing,
            });
        }
    }

    let par_idx = n - 2;
    let cur_idx = n - 1;
    let par_nat = natural_widths.get(par_idx).copied().unwrap_or(40.0);
    let cur_nat = natural_widths.get(cur_idx).copied().unwrap_or(40.0);
    let overhead = root_nat
        + crumb_overhead(entries, 0, m)
        + m.sep_w
        + m.ellipsis_w
        + separator_width(entries, par_idx, m, touch)
        + crumb_overhead(entries, par_idx, m)
        + separator_width(entries, cur_idx, m, touch)
        + crumb_overhead(entries, cur_idx, m)
        + m.item_gap * 6.0;
    let rem = trail_budget - overhead;
    let min_needed = par_nat.min(BREADCRUMB_MIN_PARENT_W) + cur_nat.min(BREADCRUMB_MIN_CURRENT_W);
    if rem < min_needed {
        return None;
    }
    let (par_w, cur_w) = allocate_two_segment_widths(
        par_nat,
        cur_nat,
        rem,
        BREADCRUMB_MIN_PARENT_W,
        BREADCRUMB_MIN_CURRENT_W,
    );
    Some(BreadcrumbPlan {
        leading: vec![make_crumb_slot(natural_widths, 0, root_nat)],
        hidden: (1..par_idx).collect(),
        trailing: vec![
            make_crumb_slot(natural_widths, par_idx, par_w),
            make_crumb_slot(natural_widths, cur_idx, cur_w),
        ],
    })
}

/// Computes a responsive single-row breadcrumb plan for desktop and mobile widths.
///
/// Progressive strategy:
/// 1. Show the full path when it fits naturally.
/// 2. For deep paths (`>= 4` entries), collapse middle ancestors into `…` while keeping
///    `Library` and as many trailing ancestors as fit.
/// 3. Truncate parent and current labels proportionally before folding `Library` into `…`.
/// 4. On narrow mobile viewports, fold `Library` into `…` (`… > Parent > Current`) and,
///    at extreme narrow widths, fall back to `… > Current` while `[<]` stays 1 tap away.
fn plan_breadcrumb_layout(
    entries: &[BreadcrumbEntry],
    natural_widths: &[f32],
    avail_w: f32,
    m: BreadcrumbMetrics,
    touch: bool,
) -> BreadcrumbPlan {
    let n = entries.len();
    if n == 0 {
        return BreadcrumbPlan {
            leading: Vec::new(),
            hidden: Vec::new(),
            trailing: Vec::new(),
        };
    }
    if n == 1 {
        return BreadcrumbPlan {
            leading: vec![make_crumb_slot(
                natural_widths,
                0,
                natural_widths.first().copied().unwrap_or(0.0),
            )],
            hidden: Vec::new(),
            trailing: Vec::new(),
        };
    }

    let safe_avail = if avail_w.is_finite() {
        avail_w.max(80.0)
    } else {
        400.0
    };
    let trail_budget = (safe_avail - m.up_btn_w - m.up_gap - m.item_gap * 2.0).max(48.0);

    // Tier 1: Full path fits without truncation or collapsing.
    if full_trail_width(entries, natural_widths, m, touch) <= trail_budget {
        let leading = (0..n)
            .map(|idx| {
                let nat = natural_widths.get(idx).copied().unwrap_or(0.0);
                make_crumb_slot(natural_widths, idx, nat)
            })
            .collect();
        return BreadcrumbPlan {
            leading,
            hidden: Vec::new(),
            trailing: Vec::new(),
        };
    }

    // Tier 2 / Tier 3: Preserve `Library` when readable.
    if n == 2 {
        return plan_two_entry_breadcrumb(entries, natural_widths, trail_budget, m, touch);
    }
    if n == 3
        && let Some(plan) =
            plan_three_entry_with_root(entries, natural_widths, trail_budget, m, touch)
    {
        return plan;
    }
    if n >= 4
        && let Some(plan) =
            plan_deep_breadcrumb_with_root(entries, natural_widths, trail_budget, m, touch)
    {
        return plan;
    }

    // Tier 4: Compact mobile mode — fold `Library` into `…`, keeping `… > Parent > Current`.
    let par_idx = n - 2;
    let cur_idx = n - 1;
    let par_nat = natural_widths.get(par_idx).copied().unwrap_or(40.0);
    let cur_nat = natural_widths.get(cur_idx).copied().unwrap_or(40.0);
    let compact_overhead = m.ellipsis_w
        + separator_width(entries, par_idx, m, touch)
        + crumb_overhead(entries, par_idx, m)
        + separator_width(entries, cur_idx, m, touch)
        + crumb_overhead(entries, cur_idx, m)
        + m.item_gap * 4.0;
    let compact_rem = trail_budget - compact_overhead;
    let compact_min =
        par_nat.min(BREADCRUMB_COMPACT_PARENT_W) + cur_nat.min(BREADCRUMB_COMPACT_CURRENT_W);
    if compact_rem >= compact_min {
        let (par_w, cur_w) = allocate_two_segment_widths(
            par_nat,
            cur_nat,
            compact_rem,
            BREADCRUMB_COMPACT_PARENT_W,
            BREADCRUMB_COMPACT_CURRENT_W,
        );
        return BreadcrumbPlan {
            leading: Vec::new(),
            hidden: (0..par_idx).collect(),
            trailing: vec![
                make_crumb_slot(natural_widths, par_idx, par_w),
                make_crumb_slot(natural_widths, cur_idx, cur_w),
            ],
        };
    }

    // Tier 5: Ultra-narrow fallback — `… > Current`, with all ancestors inside `…`.
    let fallback_overhead = m.ellipsis_w
        + separator_width(entries, cur_idx, m, touch)
        + crumb_overhead(entries, cur_idx, m)
        + m.item_gap * 2.0;
    let cur_w = (trail_budget - fallback_overhead).max(24.0).min(cur_nat);
    BreadcrumbPlan {
        leading: Vec::new(),
        hidden: (0..cur_idx).collect(),
        trailing: vec![make_crumb_slot(natural_widths, cur_idx, cur_w)],
    }
}

/// Standardized fixed-height navigation trail rendered above every Library scope header
/// so switching between Library, folders, and special views never shifts vertical layout.
pub(crate) fn draw_scope_breadcrumb(
    ui: &mut egui::Ui,
    ctx: BreadcrumbContext<'_>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let m = BreadcrumbMetrics::for_touch(ctx.touch_ergonomics);
    let popup_w = if ctx.popup_max_width.is_finite() {
        ctx.popup_max_width
            .clamp(BREADCRUMB_POPUP_MIN_W, BREADCRUMB_POPUP_MAX_W)
    } else {
        224.0
    };
    let entries = build_breadcrumb_entries(ctx.scope, ctx.tree);
    let natural_widths: Vec<f32> = entries
        .iter()
        .map(|entry| {
            ui.painter()
                .layout_no_wrap(
                    entry.label.clone(),
                    FontId::proportional(m.font_size),
                    t.text,
                )
                .size()
                .x
                .ceil()
        })
        .collect();
    let plan = plan_breadcrumb_layout(
        &entries,
        &natural_widths,
        ui.available_width(),
        m,
        ctx.touch_ergonomics,
    );

    ui.horizontal(|ui| {
        ui.set_height(m.row_h);
        ui.spacing_mut().item_spacing.x = m.item_gap;

        if entries.len() <= 1 {
            draw_root_static_crumb(ui, m, t);
            return;
        }

        if let Some((parent_scope, parent_label)) = parent_scope_for(ctx.scope) {
            if draw_breadcrumb_up_button(ui, &parent_label, m, t).clicked() {
                actions.push(LibraryAction::Navigate(parent_scope));
            }
            ui.add_space(m.up_gap);
        }

        let render = BreadcrumbRenderCtx {
            entries: &entries,
            tree: ctx.tree,
            m,
            touch: ctx.touch_ergonomics,
            popup_w,
            t,
        };

        for (pos, slot) in plan.leading.iter().enumerate() {
            if pos > 0 {
                draw_breadcrumb_separator(ui, slot.entry_index, &render, actions);
            }
            draw_breadcrumb_slot(ui, slot, &render, actions);
        }

        if !plan.hidden.is_empty() {
            if !plan.leading.is_empty() {
                draw_plain_breadcrumb_separator(ui, m, t);
            }
            draw_breadcrumb_overflow_button(ui, &plan.hidden, &render, actions);
            for slot in &plan.trailing {
                draw_breadcrumb_separator(ui, slot.entry_index, &render, actions);
                draw_breadcrumb_slot(ui, slot, &render, actions);
            }
        }
    });
}

struct BreadcrumbRenderCtx<'a> {
    entries: &'a [BreadcrumbEntry],
    tree: &'a [FolderNode],
    m: BreadcrumbMetrics,
    touch: bool,
    popup_w: f32,
    t: &'a Tokens,
}

fn draw_root_static_crumb(ui: &mut egui::Ui, m: BreadcrumbMetrics, t: &Tokens) {
    let galley = ui.painter().layout_no_wrap(
        "Library".to_string(),
        FontId::proportional(m.font_size),
        t.text_muted,
    );
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(galley.size().x.ceil(), m.row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().galley(
            pos2(
                rect.left(),
                (rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            t.text_muted,
        );
    }
}

fn draw_breadcrumb_up_button(
    ui: &mut egui::Ui,
    parent_label: &str,
    m: BreadcrumbMetrics,
    t: &Tokens,
) -> egui::Response {
    let id = ui.make_persistent_id("papercraft_breadcrumb_up_btn");
    let (_, rect) = ui.allocate_space(Vec2::new(m.up_btn_w, m.row_h));
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("Back to {parent_label}"));
    if ui.is_rect_visible(rect) {
        let hov_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered());
        let press_t =
            crate::motion::press_factor(ui.ctx(), id.with("prs"), resp.is_pointer_button_down_on());
        let active_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
        if active_t > 0.01 {
            ui.painter().rect_filled(
                rect.shrink(0.5 * press_t),
                CornerRadius::same(6),
                crate::motion::lerp_color(
                    Color32::TRANSPARENT,
                    t.border.gamma_multiply(0.52),
                    active_t,
                ),
            );
        }
        let icon_fg = crate::motion::lerp_color(t.icon_fg_muted, t.text, hov_t);
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
        paint_icon(ui.painter(), icon_rect, Icon::PrevPage, icon_fg);
    }
    resp
}

fn draw_plain_breadcrumb_separator(ui: &mut egui::Ui, m: BreadcrumbMetrics, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(m.sep_w, m.row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(12.0));
        paint_icon(ui.painter(), icon_rect, Icon::NextPage, t.icon_fg_muted);
    }
}

fn draw_breadcrumb_separator(
    ui: &mut egui::Ui,
    target_idx: usize,
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    if !separator_is_interactive(render.entries, target_idx, render.touch) {
        draw_plain_breadcrumb_separator(ui, render.m, render.t);
        return;
    }
    let Some(target) = render.entries.get(target_idx) else {
        draw_plain_breadcrumb_separator(ui, render.m, render.t);
        return;
    };
    let Some(target_path) = target.folder_path.as_deref() else {
        draw_plain_breadcrumb_separator(ui, render.m, render.t);
        return;
    };
    let parent_path = folder_parent(target_path);
    let siblings = sibling_folders_for(render.tree, target_path);
    if siblings.len() <= 1 {
        draw_plain_breadcrumb_separator(ui, render.m, render.t);
        return;
    }

    let id = ui.make_persistent_id(("papercraft_crumb_sep", target_path.to_lowercase()));
    let popup_id = id.with("siblings_popup");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (_, rect) = ui.allocate_space(Vec2::new(render.m.sep_interactive_w, render.m.row_h));
    let tip = if parent_path.is_empty() {
        "Switch top-level folder".to_string()
    } else {
        format!("Switch folder in {}", folder_leaf(parent_path))
    };
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);

    if ui.is_rect_visible(rect) {
        let hov_t =
            crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered() || menu_open);
        let open_t = crate::motion::hover_factor(ui.ctx(), id.with("open"), menu_open);
        let fill = crate::motion::lerp_color(
            crate::motion::lerp_color(
                Color32::TRANSPARENT,
                render.t.border.gamma_multiply(0.45),
                hov_t,
            ),
            render.t.accent_soft,
            open_t,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
        }
        let fg = crate::motion::lerp_color(
            crate::motion::lerp_color(render.t.icon_fg_muted, render.t.text, hov_t),
            render.t.accent_icon_fg(),
            open_t,
        );
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(12.0));
        paint_icon(ui.painter(), icon_rect, Icon::NextPage, fg);
    }

    egui::Popup::menu(&resp)
        .id(popup_id)
        .gap(4.0)
        .width(render.popup_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_sibling_folder_popup_contents(
                ui,
                SiblingPopupSpec {
                    parent_path,
                    active_path: target_path,
                    siblings: &siblings,
                    row_h: render.m.popup_row_h,
                },
                render.t,
                actions,
            );
        });
}

fn draw_breadcrumb_overflow_button(
    ui: &mut egui::Ui,
    hidden_indices: &[usize],
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    let id = ui.make_persistent_id("papercraft_breadcrumb_overflow");
    let popup_id = id.with("ancestors_popup");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let (_, rect) = ui.allocate_space(Vec2::new(render.m.ellipsis_w, render.m.row_h));
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Show hidden parent folders");

    if ui.is_rect_visible(rect) {
        let hov_t =
            crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered() || menu_open);
        let open_t = crate::motion::hover_factor(ui.ctx(), id.with("open"), menu_open);
        let fill = crate::motion::lerp_color(
            crate::motion::lerp_color(
                Color32::TRANSPARENT,
                render.t.border.gamma_multiply(0.48),
                hov_t,
            ),
            render.t.accent_soft,
            open_t,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        }
        let fg = crate::motion::lerp_color(
            crate::motion::lerp_color(render.t.icon_fg_muted, render.t.text, hov_t),
            render.t.accent_icon_fg(),
            open_t,
        );
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
        paint_icon(ui.painter(), icon_rect, Icon::More, fg);
    }

    egui::Popup::menu(&resp)
        .id(popup_id)
        .gap(4.0)
        .width(render.popup_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_hidden_ancestors_popup_contents(ui, hidden_indices, render, actions);
        });
}

fn draw_breadcrumb_slot(
    ui: &mut egui::Ui,
    slot: &VisibleCrumbSlot,
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    let Some(entry) = render.entries.get(slot.entry_index) else {
        return;
    };
    let is_last = slot.entry_index + 1 == render.entries.len();
    if is_last {
        draw_current_breadcrumb_slot(ui, entry, slot, render, actions);
    } else {
        draw_ancestor_breadcrumb_slot(ui, entry, slot, render, actions);
    }
}

fn draw_ancestor_breadcrumb_slot(
    ui: &mut egui::Ui,
    entry: &BreadcrumbEntry,
    slot: &VisibleCrumbSlot,
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    let m = render.m;
    let t = render.t;
    let id_key = entry.folder_path.as_deref().unwrap_or(entry.label.as_str());
    let id = ui.make_persistent_id(("papercraft_crumb_ancestor", id_key.to_lowercase()));
    let galley_measure = crumb_label_galley(ui, &entry.label, m.font_size, t.text_muted, slot);
    let label_w = galley_measure.size().x.min(slot.max_text_w).ceil();
    let total_w = label_w + m.crumb_hpad * 2.0;

    let (_, rect) = ui.allocate_space(Vec2::new(total_w, m.row_h));
    let tip = if slot.truncated {
        format!("{} — Go to this level", entry.label)
    } else if entry.scope == LibraryScope::All {
        "Go to Library".to_string()
    } else {
        format!("Go to {}", entry.label)
    };
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);

    let drag_over =
        entry.folder_path.is_some() && resp.dnd_hover_payload::<NotebookDragPayload>().is_some();
    if let Some(target_folder) = entry.folder_path.as_deref()
        && let Some(payload) = resp.dnd_release_payload::<NotebookDragPayload>()
    {
        actions.push(LibraryAction::MoveNotebook {
            index: payload.index,
            folder: target_folder.to_string(),
        });
    }

    if ui.is_rect_visible(rect) {
        let hov_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered());
        let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("dnd"), drag_over);
        let fill = crate::motion::lerp_color(
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hov_t),
            t.accent_soft,
            drag_t,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        }
        if drag_t > 0.02 {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.5, t.accent.gamma_multiply(drag_t)),
                StrokeKind::Inside,
            );
        }
        let fg = crate::motion::lerp_color(
            crate::motion::lerp_color(t.text_muted, t.text, hov_t),
            t.accent,
            drag_t,
        );
        let galley = crumb_label_galley(ui, &entry.label, m.font_size, fg, slot);
        ui.painter().galley(
            pos2(
                rect.left() + m.crumb_hpad,
                (rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            fg,
        );
    }

    if resp.clicked() {
        actions.push(LibraryAction::Navigate(entry.scope.clone()));
    }
}

fn draw_current_breadcrumb_slot(
    ui: &mut egui::Ui,
    entry: &BreadcrumbEntry,
    slot: &VisibleCrumbSlot,
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    let m = render.m;
    let t = render.t;
    let siblings = entry
        .folder_path
        .as_deref()
        .map(|p| sibling_folders_for(render.tree, p))
        .unwrap_or_default();

    if siblings.len() <= 1 {
        let galley = crumb_label_galley(ui, &entry.label, m.font_size, t.text, slot);
        let label_w = galley.size().x.min(slot.max_text_w).ceil();
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(label_w + m.crumb_hpad, m.row_h), Sense::hover());
        if ui.is_rect_visible(rect) {
            ui.painter().galley(
                pos2(
                    rect.left() + m.crumb_hpad * 0.5,
                    (rect.center().y - galley.size().y * 0.5).round(),
                ),
                galley,
                t.text,
            );
        }
        if slot.truncated {
            resp.on_hover_text(&entry.label);
        }
        return;
    }

    let current_path = entry.folder_path.as_deref().unwrap_or("");
    let parent_path = folder_parent(current_path);
    let id = ui.make_persistent_id(("papercraft_crumb_current", current_path.to_lowercase()));
    let popup_id = id.with("siblings_popup");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), popup_id);

    let galley_measure = crumb_label_galley(ui, &entry.label, m.font_size, t.text, slot);
    let label_w = galley_measure.size().x.min(slot.max_text_w).ceil();
    let total_w = label_w + m.crumb_hpad * 2.0 + m.chevron_extra_w;

    let (_, rect) = ui.allocate_space(Vec2::new(total_w, m.row_h));
    let tip = if slot.truncated {
        format!("{}\nSwitch sibling folder", entry.label)
    } else if parent_path.is_empty() {
        "Switch top-level folder".to_string()
    } else {
        format!("Switch sibling folder in {}", folder_leaf(parent_path))
    };
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);

    if ui.is_rect_visible(rect) {
        let hov_t =
            crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered() || menu_open);
        let open_t = crate::motion::hover_factor(ui.ctx(), id.with("open"), menu_open);
        let fill = crate::motion::lerp_color(
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hov_t),
            t.accent_soft,
            open_t,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        }
        let fg = crate::motion::lerp_color(t.text, t.accent, open_t);
        let galley = crumb_label_galley(ui, &entry.label, m.font_size, fg, slot);
        ui.painter().galley(
            pos2(
                rect.left() + m.crumb_hpad,
                (rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            fg,
        );
        let chev_fg = crate::motion::lerp_color(
            crate::motion::lerp_color(t.icon_fg_muted, t.text, hov_t),
            t.accent_icon_fg(),
            open_t,
        );
        let chev_rect = Rect::from_center_size(
            pos2(rect.right() - m.crumb_hpad - 5.5, rect.center().y + 0.5),
            Vec2::splat(11.5),
        );
        paint_icon(ui.painter(), chev_rect, Icon::ChevronDown, chev_fg);
    }

    egui::Popup::menu(&resp)
        .id(popup_id)
        .gap(4.0)
        .width(render.popup_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_sibling_folder_popup_contents(
                ui,
                SiblingPopupSpec {
                    parent_path,
                    active_path: current_path,
                    siblings: &siblings,
                    row_h: m.popup_row_h,
                },
                t,
                actions,
            );
        });
}

fn crumb_label_galley(
    ui: &egui::Ui,
    label: &str,
    font_size: f32,
    color: Color32,
    slot: &VisibleCrumbSlot,
) -> std::sync::Arc<egui::Galley> {
    if slot.truncated {
        truncated_galley(ui, label, font_size, color, slot.max_text_w)
    } else {
        ui.painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(font_size), color)
    }
}

struct BreadcrumbPopupRowSpec<'a> {
    icon: Icon,
    icon_color: Color32,
    label: &'a str,
    indent: f32,
    selected: bool,
    selected_fill: Color32,
    selected_text: Color32,
    count: Option<usize>,
    row_h: f32,
}

fn draw_breadcrumb_popup_header(ui: &mut egui::Ui, title: &str, t: &Tokens) {
    let max_w = (ui.available_width() - 8.0).max(40.0);
    let galley = truncated_galley(ui, title, 11.0, t.text_muted, max_w);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().galley(
            pos2(
                rect.left() + 6.0,
                (rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            t.text_muted,
        );
    }
    ui.add_space(2.0);
}

fn draw_breadcrumb_popup_row(
    ui: &mut egui::Ui,
    spec: BreadcrumbPopupRowSpec<'_>,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().clamp(80.0, 320.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, spec.row_h), Sense::click());
    let mut is_truncated = false;
    if ui.is_rect_visible(rect) {
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            resp.is_pointer_button_down_on(),
        );
        let active_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
        let rest_fill = crate::motion::lerp_color(
            Color32::TRANSPARENT,
            t.border.gamma_multiply(0.45),
            active_t,
        );
        let fill = if spec.selected {
            crate::motion::lerp_color(
                spec.selected_fill,
                t.border.gamma_multiply(0.45),
                active_t * 0.25,
            )
        } else {
            rest_fill
        };
        if fill.a() > 0 {
            crate::squircle::paint_squircle_filled(
                ui.painter(),
                rect.shrink(0.25 * press_t),
                7.0,
                fill,
            );
        }

        let left_x = rect.left() + 8.0 + spec.indent;
        let icon_rect =
            Rect::from_center_size(pos2(left_x + 7.5, rect.center().y), Vec2::splat(14.5));
        paint_icon(ui.painter(), icon_rect, spec.icon, spec.icon_color);

        let count_galley = (!spec.selected)
            .then(|| spec.count.filter(|c| *c > 0))
            .flatten()
            .map(|count| {
                ui.painter().layout_no_wrap(
                    count.to_string(),
                    FontId::proportional(11.0),
                    t.text_muted,
                )
            });
        let right_reserve = if spec.selected {
            24.0
        } else if let Some(ref cg) = count_galley {
            cg.size().x.ceil() + 16.0
        } else {
            10.0
        };
        let label_x = left_x + 21.0;
        let label_max_w = (rect.right() - right_reserve - label_x).max(24.0);
        let font_size = if spec.row_h >= 34.0 { 13.5 } else { 13.0 };
        let fg = if spec.selected {
            spec.selected_text
        } else {
            t.text
        };
        let natural_w = ui
            .painter()
            .layout_no_wrap(spec.label.to_string(), FontId::proportional(font_size), fg)
            .size()
            .x;
        is_truncated = natural_w > label_max_w + 0.5;
        let galley = truncated_galley(ui, spec.label, font_size, fg, label_max_w);
        ui.painter().galley(
            pos2(label_x, (rect.center().y - galley.size().y * 0.5).round()),
            galley,
            fg,
        );

        if spec.selected {
            let check_rect = Rect::from_center_size(
                pos2(rect.right() - 13.0, rect.center().y),
                Vec2::splat(13.5),
            );
            paint_icon(ui.painter(), check_rect, Icon::Check, spec.selected_text);
        } else if let Some(cg) = count_galley {
            ui.painter().galley(
                pos2(
                    rect.right() - 8.0 - cg.size().x,
                    (rect.center().y - cg.size().y * 0.5).round(),
                ),
                cg,
                t.text_muted,
            );
        }
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if is_truncated {
        resp.on_hover_text(spec.label)
    } else {
        resp
    }
}

fn draw_scrollable_breadcrumb_popup(
    ui: &mut egui::Ui,
    scroll_salt: (&str, &str),
    t: &Tokens,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let scroll_id = ui.make_persistent_id(scroll_salt);
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(scroll_salt)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_height(BREADCRUMB_POPUP_MAX_H)
        .auto_shrink([false, true]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(ui, add_contents);
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 4.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_simple(
            ui,
            &scroll_out,
            rail_rect,
            1.5,
            crate::scrollbar::ScrollBarVariant::Slim,
            t,
        );
    }
}

struct SiblingPopupSpec<'a> {
    parent_path: &'a str,
    active_path: &'a str,
    siblings: &'a [FolderNode],
    row_h: f32,
}

fn draw_sibling_folder_popup_contents(
    ui: &mut egui::Ui,
    spec: SiblingPopupSpec<'_>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let header = if spec.parent_path.is_empty() {
        "In Library".to_string()
    } else {
        format!("In {}", folder_leaf(spec.parent_path))
    };
    draw_breadcrumb_popup_header(ui, &header, t);
    draw_scrollable_breadcrumb_popup(
        ui,
        ("papercraft_crumb_siblings_scroll", spec.parent_path),
        t,
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for node in spec.siblings {
                let is_active = node.path.eq_ignore_ascii_case(spec.active_path);
                let vis = folder_visual_colors(node.color, t);
                let icon = folder_nav_icon(NavMode::Popup, is_active);
                let resp = draw_breadcrumb_popup_row(
                    ui,
                    BreadcrumbPopupRowSpec {
                        icon,
                        icon_color: vis.icon,
                        label: node.name(),
                        indent: 0.0,
                        selected: is_active,
                        selected_fill: vis.soft_fill,
                        selected_text: vis.selected_text,
                        count: (node.total_notebooks > 0).then_some(node.total_notebooks),
                        row_h: spec.row_h,
                    },
                    t,
                );
                if resp.clicked() {
                    if !is_active {
                        actions.push(LibraryAction::Navigate(LibraryScope::Folder(
                            node.path.clone(),
                        )));
                    }
                    ui.close();
                }
            }
        },
    );
}

fn draw_hidden_ancestors_popup_contents(
    ui: &mut egui::Ui,
    hidden_indices: &[usize],
    render: &BreadcrumbRenderCtx<'_>,
    actions: &mut Vec<LibraryAction>,
) {
    let t = render.t;
    draw_breadcrumb_popup_header(ui, "Parent levels", t);
    draw_scrollable_breadcrumb_popup(
        ui,
        ("papercraft_crumb_hidden_scroll", "ancestors"),
        t,
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (depth_offset, &entry_idx) in hidden_indices.iter().enumerate() {
                let Some(entry) = render.entries.get(entry_idx) else {
                    continue;
                };
                let (icon, icon_color) = match &entry.scope {
                    LibraryScope::All => (Icon::Library, t.icon_fg),
                    LibraryScope::Folder(path) => {
                        let custom = render
                            .tree
                            .iter()
                            .find(|n| n.path.eq_ignore_ascii_case(path))
                            .and_then(|n| n.color);
                        (
                            folder_nav_icon(NavMode::Popup, false),
                            folder_visual_colors(custom, t).icon,
                        )
                    }
                    other => (other.icon(), t.icon_fg),
                };
                let indent = (depth_offset.min(4) as f32) * 8.0;
                let resp = draw_breadcrumb_popup_row(
                    ui,
                    BreadcrumbPopupRowSpec {
                        icon,
                        icon_color,
                        label: &entry.label,
                        indent,
                        selected: false,
                        selected_fill: t.accent_soft,
                        selected_text: t.accent,
                        count: None,
                        row_h: render.m.popup_row_h,
                    },
                    t,
                );
                if resp.clicked() {
                    actions.push(LibraryAction::Navigate(entry.scope.clone()));
                    ui.close();
                }
            }
        },
    );
}

/// Layout specification for the folder cards grid in the Home library.
pub(crate) struct FolderGridSpec<'a> {
    pub(crate) nodes: &'a [FolderNode],
    pub(crate) parent_path: &'a str,
    pub(crate) show_new_folder_card: bool,
    pub(crate) cols: usize,
    pub(crate) tile_w: f32,
    pub(crate) gap: f32,
}

/// Layout specification for folder list rows in the Home library when List view is active.
pub(crate) struct FolderListSpec<'a> {
    pub(crate) nodes: &'a [FolderNode],
    pub(crate) parent_path: &'a str,
    pub(crate) show_new_folder_row: bool,
    pub(crate) list_w: f32,
}

#[derive(Clone, Copy)]
enum FolderGridSlot<'a> {
    Folder(&'a FolderNode),
    NewFolder,
}

fn push_arc_points(
    out: &mut Vec<egui::Pos2>,
    center: egui::Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    segments: usize,
) {
    let steps = segments.max(1);
    for i in 0..=steps {
        let frac = i as f32 / steps as f32;
        let angle = start_angle + (end_angle - start_angle) * frac;
        out.push(pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
}

#[derive(Clone, Copy)]
struct FolderSilhouetteShape {
    rect: Rect,
    tab_w: f32,
    tab_h: f32,
    r_tab: f32,
    r_body: f32,
}

impl FolderSilhouetteShape {
    fn for_card(rect: Rect) -> Self {
        Self {
            rect,
            tab_w: (rect.width() * 0.38).clamp(72.0, 118.0),
            tab_h: 15.0,
            r_tab: 8.0,
            r_body: 14.0,
        }
    }

    fn body_rect(self) -> Rect {
        Rect::from_min_max(
            pos2(self.rect.left(), self.rect.top() + self.tab_h),
            self.rect.max,
        )
    }
}

/// Computes the clockwise perimeter of a file-folder silhouette (top-left tab + rounded body).
fn folder_silhouette_points(shape: FolderSilhouetteShape) -> Vec<egui::Pos2> {
    let rect = shape.rect;
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();
    let body_top = top + shape.tab_h;
    let max_tab_right = (right - shape.r_body - 12.0).max(left + 24.0);
    let tab_right = (left + shape.tab_w).min(max_tab_right);
    let r_tab = shape
        .r_tab
        .min(shape.tab_h * 0.6)
        .min((tab_right - left) * 0.25)
        .max(2.0);
    let r_body = shape
        .r_body
        .min((right - left) * 0.2)
        .min((bottom - body_top) * 0.2)
        .max(4.0);
    let r_join = (shape.tab_h - r_tab).clamp(2.0, 4.5);

    let mut pts = Vec::with_capacity(32);
    // Top-left corner of folder tab
    push_arc_points(
        &mut pts,
        pos2(left + r_tab, top + r_tab),
        r_tab,
        std::f32::consts::PI,
        1.5 * std::f32::consts::PI,
        5,
    );
    // Top-right corner of folder tab
    push_arc_points(
        &mut pts,
        pos2(tab_right - r_tab, top + r_tab),
        r_tab,
        1.5 * std::f32::consts::PI,
        std::f32::consts::TAU,
        5,
    );
    // Smooth concave join from tab right edge onto body top edge
    push_arc_points(
        &mut pts,
        pos2(tab_right + r_join, body_top - r_join),
        r_join,
        std::f32::consts::PI,
        0.5 * std::f32::consts::PI,
        4,
    );
    // Top-right corner of folder body
    push_arc_points(
        &mut pts,
        pos2(right - r_body, body_top + r_body),
        r_body,
        1.5 * std::f32::consts::PI,
        std::f32::consts::TAU,
        6,
    );
    // Bottom-right corner of folder body
    push_arc_points(
        &mut pts,
        pos2(right - r_body, bottom - r_body),
        r_body,
        0.0,
        0.5 * std::f32::consts::PI,
        6,
    );
    // Bottom-left corner of folder body
    push_arc_points(
        &mut pts,
        pos2(left + r_body, bottom - r_body),
        r_body,
        0.5 * std::f32::consts::PI,
        std::f32::consts::PI,
        6,
    );
    pts
}

fn paint_folder_silhouette_fill(
    p: &egui::Painter,
    shape: FolderSilhouetteShape,
    tab_fill: Color32,
    body_fill: Color32,
) {
    let rect = shape.rect;
    let body_top = rect.top() + shape.tab_h;
    let max_tab_right = (rect.right() - shape.r_body - 12.0).max(rect.left() + 24.0);
    let tab_right = (rect.left() + shape.tab_w).min(max_tab_right);
    let r_tab_u8 = shape
        .r_tab
        .min(shape.tab_h * 0.6)
        .min((tab_right - rect.left()) * 0.25)
        .round()
        .clamp(2.0, 255.0) as u8;
    let r_body_u8 = shape.r_body.round().clamp(4.0, 255.0) as u8;

    let tab_rect = Rect::from_min_max(rect.min, pos2(tab_right, body_top + 4.0));
    p.rect_filled(
        tab_rect,
        CornerRadius {
            nw: r_tab_u8,
            ne: r_tab_u8,
            sw: 0,
            se: 0,
        },
        tab_fill,
    );

    let body_rect = shape.body_rect();
    p.rect_filled(
        body_rect,
        CornerRadius {
            nw: 0,
            ne: r_body_u8,
            sw: r_body_u8,
            se: r_body_u8,
        },
        body_fill,
    );
}

/// Legacy monochrome emoji presets saved by older clients. Each entry maps by index to
/// the equivalent Lucide preset in `FOLDER_ICON_PRESETS`, so existing folders display the
/// new icon without rewriting their saved value. Every emoji exists in the bundled
/// monochrome `NotoEmoji-Regular` font for values outside that preset list.
pub(crate) const FOLDER_EMOJI_PRESETS: &[(&str, &str)] = &[
    ("Books", "📚"),
    ("Open Book", "📖"),
    ("Memo", "📝"),
    ("Pencil", "✏️"),
    ("Ruler", "📏"),
    ("Abacus", "🧮"),
    ("Microscope", "🔬"),
    ("Test Tube", "🧪"),
    ("Atom", "⚛️"),
    ("Brain", "🧠"),
    ("Light Bulb", "💡"),
    ("Globe", "🌍"),
    ("Compass", "🧭"),
    ("Graduation", "🎓"),
    ("Briefcase", "💼"),
    ("Laptop", "💻"),
    ("Gear", "⚙️"),
    ("Chart", "📈"),
    ("Calendar", "📅"),
    ("Clock", "⏰"),
    ("Pin", "📌"),
    ("Bookmark", "🔖"),
    ("Star", "⭐"),
    ("Heart", "❤️"),
    ("Fire", "🔥"),
    ("Lightning", "⚡"),
    ("Trophy", "🏆"),
    ("Target", "🎯"),
    ("Palette", "🎨"),
    ("Music", "🎵"),
    ("Camera", "📷"),
    ("Rocket", "🚀"),
    ("Home", "🏠"),
    ("Coffee", "☕"),
    ("Leaf", "🌿"),
    ("Sparkles", "✨"),
];

/// Prefix that marks a folder icon value as a Lucide preset name instead of a legacy emoji.
pub(crate) const FOLDER_LUCIDE_PREFIX: &str = "lucide:";

/// Lucide presets shown in the folder customization modal. The first entries mirror the
/// legacy emoji list by index; the last ones are Lucide-only additions. Stored as
/// `lucide:<svg-name>` so existing emoji values keep working.
pub(crate) const FOLDER_ICON_PRESETS: &[(&str, &str, Icon)] = &[
    ("Books", "lucide:library", Icon::FolderBooks),
    ("Open Book", "lucide:book-open", Icon::FolderOpenBook),
    ("Memo", "lucide:notebook-pen", Icon::FolderMemo),
    ("Pencil", "lucide:pencil", Icon::FolderPencil),
    ("Ruler", "lucide:ruler", Icon::FolderRuler),
    ("Abacus", "lucide:calculator", Icon::FolderAbacus),
    ("Microscope", "lucide:microscope", Icon::FolderMicroscope),
    ("Test Tube", "lucide:test-tube", Icon::FolderTestTube),
    ("Atom", "lucide:atom", Icon::FolderAtom),
    ("Brain", "lucide:brain", Icon::FolderBrain),
    ("Light Bulb", "lucide:lightbulb", Icon::FolderLightBulb),
    ("Globe", "lucide:globe", Icon::FolderGlobe),
    ("Compass", "lucide:compass", Icon::FolderCompass),
    (
        "Graduation",
        "lucide:graduation-cap",
        Icon::FolderGraduation,
    ),
    ("Briefcase", "lucide:briefcase", Icon::FolderBriefcase),
    ("Laptop", "lucide:laptop", Icon::FolderLaptop),
    ("Gear", "lucide:settings-2", Icon::FolderGear),
    ("Chart", "lucide:chart-column", Icon::FolderChart),
    ("Calendar", "lucide:calendar", Icon::FolderCalendar),
    ("Clock", "lucide:clock", Icon::FolderClock),
    ("Pin", "lucide:pin", Icon::FolderPin),
    ("Bookmark", "lucide:bookmark", Icon::FolderBookmark),
    ("Star", "lucide:star", Icon::FolderStar),
    ("Heart", "lucide:heart", Icon::FolderHeart),
    ("Fire", "lucide:flame", Icon::FolderFire),
    ("Lightning", "lucide:zap", Icon::FolderLightning),
    ("Trophy", "lucide:trophy", Icon::FolderTrophy),
    ("Target", "lucide:target", Icon::FolderTarget),
    ("Palette", "lucide:palette", Icon::FolderPalette),
    ("Music", "lucide:music-2", Icon::FolderMusic),
    ("Camera", "lucide:camera", Icon::FolderCamera),
    ("Rocket", "lucide:rocket", Icon::FolderRocket),
    ("Home", "lucide:house", Icon::FolderHome),
    ("Coffee", "lucide:coffee", Icon::FolderCoffee),
    ("Leaf", "lucide:leaf", Icon::FolderLeaf),
    ("Sparkles", "lucide:sparkles", Icon::FolderSparkles),
    // Appended after the legacy-emoji equivalents so index-based migration stays stable.
    ("Cloud", "lucide:cloud", Icon::FolderCloud),
    ("Lock", "lucide:lock", Icon::FolderLock),
    ("Bell", "lucide:bell", Icon::FolderBell),
];

/// Resolves a stored folder icon value to a Lucide preset, if it is a new-format value.
pub(crate) fn folder_lucide_icon(value: &str) -> Option<Icon> {
    if !value.starts_with(FOLDER_LUCIDE_PREFIX) {
        return None;
    }
    FOLDER_ICON_PRESETS
        .iter()
        .find_map(|&(_, token, icon)| (token == value).then_some(icon))
}

/// Resolves a stored value to a Lucide icon, including legacy preset emojis. Emoji
/// values outside the old preset list have no equivalent and keep their emoji rendering.
pub(crate) fn folder_icon_for_value(value: &str) -> Option<Icon> {
    folder_lucide_icon(value).or_else(|| {
        FOLDER_EMOJI_PRESETS
            .iter()
            .position(|&(_, emoji)| emoji == value)
            .and_then(|idx| FOLDER_ICON_PRESETS.get(idx))
            .map(|&(_, _, icon)| icon)
    })
}

/// Whether a selected stored value corresponds to a preset token in the icon picker.
pub(crate) fn folder_icon_value_matches(selected: Option<&str>, token: &str) -> bool {
    selected.is_some_and(|value| {
        value == token || folder_icon_for_value(value) == folder_lucide_icon(token)
    })
}

/// Paints a folder icon as Lucide whenever an equivalent preset exists, so folders saved
/// with legacy emojis show the new icon without any manual change.
pub(crate) fn paint_folder_icon(
    ui: &egui::Ui,
    center: egui::Pos2,
    visual_size: f32,
    value: &str,
    fg: Color32,
) {
    if let Some(icon) = folder_icon_for_value(value) {
        paint_icon(
            ui.painter(),
            Rect::from_center_size(center, Vec2::splat(visual_size)),
            icon,
            fg,
        );
    } else {
        paint_folder_emoji(ui, center, visual_size, value, fg);
    }
}

/// Returns the font id for rendering monochrome folder emojis at approximately `visual_size` pt.
/// Compensates for the `0.81` `FontTweak` scale applied to `NotoEmoji-Regular`.
pub(crate) fn folder_emoji_font_id(ctx: &egui::Context, visual_size: f32) -> FontId {
    let size = (visual_size / 0.81).max(6.0);
    let mono_family = egui::FontFamily::Name(crate::FOLDER_EMOJI_FONT_FAMILY.into());
    let has_mono = ctx.fonts(|f| f.definitions().families.contains_key(&mono_family));
    let family = if has_mono {
        mono_family
    } else {
        egui::FontFamily::Proportional
    };
    FontId::new(size, family)
}

/// Paints a single monochrome emoji centered at `center` with exact foreground tint `fg`.
pub(crate) fn paint_folder_emoji(
    ui: &egui::Ui,
    center: egui::Pos2,
    visual_size: f32,
    emoji: &str,
    fg: Color32,
) {
    let font_id = folder_emoji_font_id(ui.ctx(), visual_size);
    let galley = ui.painter().layout_no_wrap(emoji.to_string(), font_id, fg);
    let pos = pos2(
        center.x - galley.rect.center().x,
        center.y - galley.rect.center().y,
    );
    ui.painter().galley(pos, galley, fg);
}

/// Paints the folder card SVG tinted with the folder's color (or active theme accent by default)
/// plus an optional Lucide preset (or legacy emoji) centered on the front flap in the
/// highest-contrast dark or light foreground.
pub(crate) fn paint_folder_card_artwork(
    ui: &egui::Ui,
    svg_rect: Rect,
    color: Option<Color>,
    icon: Option<&str>,
    alpha: f32,
    t: &Tokens,
) {
    let tint = folder_card_tint(color, t);
    crate::icons::paint_folder_card_icon(ui.painter(), svg_rect, tint, alpha);
    if let Some(icon) = icon {
        let fg = crate::icons::folder_card_icon_fg(tint).gamma_multiply(alpha.clamp(0.0, 1.0));
        let center = pos2(
            svg_rect.left() + svg_rect.width() * 0.5,
            svg_rect.top() + svg_rect.height() * 0.605,
        );
        let visual_size = (svg_rect.height() * 0.27).clamp(10.0, 44.0);
        paint_folder_icon(ui, center, visual_size, icon, fg);
    }
}

/// Returns the tint passed to `Icon::FolderCard`: the faithful user-chosen custom folder color,
/// or the active theme accent (`Light`, `Dark`, or Infinite Theme) when uncolored.
pub(crate) fn folder_card_tint(custom: Option<Color>, t: &Tokens) -> Option<Color32> {
    Some(folder_visual_colors(custom, t).fill)
}

/// Lays out folder cards (plus an optional dashed New Folder card) in the library grid.
pub(crate) fn draw_subfolder_tiles(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    spec: &FolderGridSpec<'_>,
    t: &Tokens,
) -> Vec<Rect> {
    let full_tree = folder_tree(app);
    let can_add =
        full_tree.len() < MAX_LIBRARY_FOLDERS && folder_depth(spec.parent_path) < MAX_FOLDER_DEPTH;
    let touch_ergonomics = app.view.touch_ergonomics_active;

    let mut slots: Vec<FolderGridSlot<'_>> =
        spec.nodes.iter().map(FolderGridSlot::Folder).collect();
    if spec.show_new_folder_card && can_add {
        slots.push(FolderGridSlot::NewFolder);
    }

    let mut actions = Vec::new();
    let mut rects = Vec::new();
    let cols = spec.cols.max(1);
    let grid_w = cols as f32 * spec.tile_w + cols.saturating_sub(1) as f32 * spec.gap;

    for (row_idx, row) in slots.chunks(cols).enumerate() {
        if row_idx > 0 {
            ui.add_space(spec.gap);
        }
        let (row_rect, _) =
            ui.allocate_exact_size(Vec2::new(grid_w, FOLDER_CARD_HEIGHT), Sense::hover());
        for (col_idx, &slot) in row.iter().enumerate() {
            let cell_min = pos2(
                row_rect.left() + col_idx as f32 * (spec.tile_w + spec.gap),
                row_rect.top(),
            );
            let cell_rect =
                Rect::from_min_size(cell_min, Vec2::new(spec.tile_w, FOLDER_CARD_HEIGHT));
            let mut cell_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cell_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            match slot {
                FolderGridSlot::Folder(node) => {
                    let card_spec = FolderCardDrawSpec {
                        node,
                        tree: &full_tree,
                        sync_status: app.session.folder_sync_status(&node.path),
                        tile_w: spec.tile_w,
                        can_add,
                        touch_ergonomics,
                    };
                    rects.push(draw_folder_tile(&mut cell_ui, &card_spec, t, &mut actions));
                }
                FolderGridSlot::NewFolder => {
                    draw_new_folder_card(
                        &mut cell_ui,
                        spec.tile_w,
                        spec.parent_path,
                        t,
                        &mut actions,
                    );
                }
            }
        }
    }
    for action in actions {
        apply_library_action(app, action);
    }
    rects
}

struct FolderCardDrawSpec<'a> {
    node: &'a FolderNode,
    tree: &'a [FolderNode],
    sync_status: papercraft_sync::EntitySyncStatus,
    tile_w: f32,
    can_add: bool,
    touch_ergonomics: bool,
}

fn draw_folder_tile(
    ui: &mut egui::Ui,
    spec: &FolderCardDrawSpec<'_>,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) -> Rect {
    let node = spec.node;
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(spec.tile_w, FOLDER_CARD_HEIGHT), Sense::click());
    let id = ui
        .scope_id()
        .with(("folder_tile", node.path.to_lowercase()));
    let drag_over = resp.dnd_hover_payload::<NotebookDragPayload>().is_some();
    if let Some(payload) = resp.dnd_release_payload::<NotebookDragPayload>() {
        actions.push(LibraryAction::MoveNotebook {
            index: payload.index,
            folder: node.path.clone(),
        });
    }
    let chevron_id = id.with("chevron");
    let badge_id = id.with("sync_badge");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), chevron_id.with("popup"));
    let hovered = resp.contains_pointer();
    let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), hovered || menu_open);
    let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("dnd"), drag_over);
    let active_t = hover_t.max(drag_t);
    let vis = folder_visual_colors(node.color, t);

    let caption_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - FOLDER_CAPTION_HEIGHT),
        rect.max,
    );
    let artwork_rect = Rect::from_min_max(rect.min, pos2(rect.right(), caption_rect.top()));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if drag_t > 0.02 {
            p.rect_filled(
                rect,
                CornerRadius::same(14),
                vis.soft_fill.gamma_multiply(0.55 * drag_t),
            );
            p.rect_stroke(
                rect,
                CornerRadius::same(14),
                Stroke::new(1.5, vis.icon.gamma_multiply(drag_t)),
                StrokeKind::Inside,
            );
        }
        let svg_h = (artwork_rect.height() + 18.0)
            .min((spec.tile_w * 0.84) / crate::icons::FOLDER_CARD_SVG_ASPECT)
            .clamp(112.0, 156.0);
        let svg_w = svg_h * crate::icons::FOLDER_CARD_SVG_ASPECT;
        let svg_center = pos2(
            artwork_rect.center().x,
            artwork_rect.center().y + 3.0 - 2.5 * active_t,
        );
        let svg_rect = Rect::from_center_size(svg_center, Vec2::new(svg_w, svg_h));
        paint_folder_card_artwork(ui, svg_rect, node.color, node.icon.as_deref(), 1.0, t);
    }

    let title_color = crate::motion::lerp_color(t.text, vis.selected_text, active_t * 0.65);
    let caption = crate::home::draw_grid_item_caption(
        ui,
        &crate::home::GridCaptionSpec {
            caption_rect,
            title: node.name(),
            title_color,
            subtitle: None,
            sync_status: Some(spec.sync_status),
            badge_id: Some(badge_id),
            chevron_id,
            chevron_tooltip: "Folder actions",
            touch_ergonomics: spec.touch_ergonomics,
            opacity: 1.0,
        },
        t,
    );

    let tile_menu_w = 252.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
    egui::Popup::menu(&caption.chevron_resp)
        .width(tile_menu_w)
        .show(|ui| folder_menu_contents(ui, node, spec.tree, spec.can_add, t, actions));
    egui::Popup::context_menu(&resp)
        .width(tile_menu_w)
        .show(|ui| folder_menu_contents(ui, node, spec.tree, spec.can_add, t, actions));
    let (sync_label, _, _, _) =
        crate::account_modal::notebook_status_badge_style(spec.sync_status, t);
    if !caption.chevron_resp.clicked()
        && resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Open {}\nSync status: {sync_label}",
                display_folder_path(&node.path)
            ))
            .clicked()
    {
        actions.push(LibraryAction::Navigate(LibraryScope::Folder(
            node.path.clone(),
        )));
    }
    rect
}

fn draw_new_folder_card(
    ui: &mut egui::Ui,
    tile_w: f32,
    parent_path: &str,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(tile_w, FOLDER_CARD_HEIGHT), Sense::click());
    let id = ui
        .scope_id()
        .with(("new_folder_card", parent_path.to_lowercase()));
    let drag_over = resp.dnd_hover_payload::<NotebookDragPayload>().is_some();
    if let Some(payload) = resp.dnd_release_payload::<NotebookDragPayload>() {
        actions.push(LibraryAction::NewFolder {
            parent: parent_path.to_string(),
            move_notebook: Some(payload.index),
        });
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered());
        let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("dnd"), drag_over);
        let active_t = hover_t.max(drag_t);

        let caption_rect = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - FOLDER_CAPTION_HEIGHT),
            rect.max,
        );
        let artwork_rect = Rect::from_min_max(rect.min, pos2(rect.right(), caption_rect.top()));
        let body_w = (tile_w * 0.62).clamp(124.0, 152.0);
        let body_h = (body_w * 0.72).min(artwork_rect.height() - 18.0).max(80.0);
        let silhouette_rect = Rect::from_center_size(
            pos2(
                artwork_rect.center().x,
                artwork_rect.center().y - 2.5 * active_t,
            ),
            Vec2::new(body_w, body_h),
        );
        let shape = FolderSilhouetteShape::for_card(silhouette_rect);
        let body_rect = shape.body_rect();

        let base_fill = if t.is_dark {
            crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.25)
        } else {
            crate::motion::lerp_color(t.panel_bg, t.toolbar_bg, 0.35)
        };
        let fill =
            crate::motion::lerp_color(base_fill, t.accent_soft.gamma_multiply(0.45), active_t);
        paint_folder_silhouette_fill(p, shape, fill, fill);

        let mut outline_pts = folder_silhouette_points(shape);
        if let Some(&first) = outline_pts.first() {
            outline_pts.push(first);
        }
        let dash_stroke = Stroke::new(
            crate::motion::lerp_f32(1.15, 1.5, active_t),
            crate::motion::lerp_color(t.border, t.accent, active_t),
        );
        p.add(egui::Shape::dashed_line(
            &outline_pts,
            dash_stroke,
            5.5,
            4.0,
        ));

        let badge_d = 38.0_f32;
        let badge_center = body_rect.center();
        let badge_fill = crate::motion::lerp_color(
            if t.is_dark { t.field_bg } else { t.toolbar_bg },
            t.accent_soft,
            active_t,
        );
        p.circle_filled(badge_center, badge_d * 0.5, badge_fill);
        let icon_rect = Rect::from_center_size(badge_center, Vec2::splat(18.0));
        paint_icon(p, icon_rect, Icon::FolderPlus, t.accent_icon_fg());

        let label_color = crate::motion::lerp_color(t.text, t.accent, active_t);
        let mut label_job = egui::text::LayoutJob::single_section(
            "New Folder".to_string(),
            egui::TextFormat {
                font_id: FontId::proportional(14.0),
                color: label_color,
                ..Default::default()
            },
        );
        label_job.halign = egui::Align::Center;
        label_job.wrap.max_width = caption_rect.width().max(8.0);
        label_job.wrap.max_rows = 1;
        label_job.wrap.overflow_character = Some('…');
        let label_galley = p.layout_job(label_job);
        p.galley(
            pos2(caption_rect.center().x, caption_rect.top() + 2.0),
            label_galley,
            label_color,
        );
    }

    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Create a new folder. Drop a notebook here to file it in a new folder.")
        .clicked()
    {
        actions.push(LibraryAction::NewFolder {
            parent: parent_path.to_string(),
            move_notebook: None,
        });
    }
}

/// Lays out folder rows (plus an optional New Folder list row) in List view.
pub(crate) fn draw_subfolder_list(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    spec: &FolderListSpec<'_>,
    t: &Tokens,
) -> Vec<Rect> {
    let full_tree = folder_tree(app);
    let can_add =
        full_tree.len() < MAX_LIBRARY_FOLDERS && folder_depth(spec.parent_path) < MAX_FOLDER_DEPTH;
    let touch_ergonomics = app.view.touch_ergonomics_active;
    let mut actions = Vec::new();
    let mut rects = Vec::new();

    for (idx, node) in spec.nodes.iter().enumerate() {
        if idx > 0 {
            ui.add_space(8.0);
        }
        let sync_status = app.session.folder_sync_status(&node.path);
        rects.push(draw_folder_list_row(
            ui,
            node,
            &full_tree,
            sync_status,
            spec.list_w,
            can_add,
            touch_ergonomics,
            t,
            &mut actions,
        ));
    }
    if spec.show_new_folder_row && can_add {
        if !spec.nodes.is_empty() {
            ui.add_space(8.0);
        }
        draw_new_folder_list_row(ui, spec.list_w, spec.parent_path, t, &mut actions);
    }

    for action in actions {
        apply_library_action(app, action);
    }
    rects
}

#[allow(clippy::too_many_arguments)]
fn draw_folder_list_row(
    ui: &mut egui::Ui,
    node: &FolderNode,
    tree: &[FolderNode],
    sync_status: papercraft_sync::EntitySyncStatus,
    list_w: f32,
    can_add: bool,
    touch_ergonomics: bool,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) -> Rect {
    let row_h = 56.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(list_w, row_h), Sense::click());
    let id = ui
        .scope_id()
        .with(("folder_list_row", node.path.to_lowercase()));
    let drag_over = resp.dnd_hover_payload::<NotebookDragPayload>().is_some();
    if let Some(payload) = resp.dnd_release_payload::<NotebookDragPayload>() {
        actions.push(LibraryAction::MoveNotebook {
            index: payload.index,
            folder: node.path.clone(),
        });
    }

    let more_rect = Rect::from_center_size(
        pos2(rect.right() - 12.0 - 13.0, rect.center().y),
        Vec2::splat(26.0),
    );
    let more_hit = if touch_ergonomics {
        more_rect.expand(6.0).intersect(rect)
    } else {
        more_rect
    };
    let more_id = id.with("more");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
    let more = ui
        .interact(more_hit, more_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Folder actions");
    let hovered = resp.contains_pointer() || more.hovered() || menu_open;

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), hovered);
        let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("dnd"), drag_over);
        let active_t = hover_t.max(drag_t);
        let vis = folder_visual_colors(node.color, t);
        let has_color = node.color.is_some();

        let row_fill = if has_color {
            let rest = crate::motion::lerp_color(
                t.field_bg,
                vis.soft_fill,
                if t.is_dark { 0.55 } else { 0.65 },
            );
            let hov = crate::motion::lerp_color(rest, vis.soft_fill, 0.45);
            crate::motion::lerp_color(
                crate::motion::lerp_color(rest, hov, hover_t),
                vis.soft_fill,
                drag_t * 0.5,
            )
        } else {
            crate::motion::lerp_color(t.field_bg, vis.soft_fill, active_t * 0.45)
        };
        let rest_border = if has_color {
            crate::motion::lerp_color(t.border, vis.icon, if t.is_dark { 0.50 } else { 0.52 })
        } else {
            t.border
        };
        let border_stroke = Stroke::new(
            crate::motion::lerp_f32(1.0, 1.4, active_t),
            crate::motion::lerp_color(rest_border, vis.icon, active_t),
        );
        p.rect_filled(rect, CornerRadius::same(10), row_fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            border_stroke,
            StrokeKind::Inside,
        );

        // Left folder badge
        let badge_rect = Rect::from_center_size(
            pos2(rect.left() + 12.0 + 17.0, rect.center().y),
            Vec2::splat(34.0),
        );
        let badge_fill = if node.icon.is_some() {
            vis.fill
        } else if has_color {
            crate::motion::lerp_color(vis.soft_fill, vis.fill, active_t * 0.22)
        } else {
            crate::motion::lerp_color(
                if t.is_dark {
                    t.toolbar_bg
                } else {
                    t.accent_soft
                },
                vis.soft_fill,
                active_t,
            )
        };
        p.rect_filled(badge_rect, CornerRadius::same(8), badge_fill);
        if node.icon.is_some() && has_color {
            p.rect_stroke(
                badge_rect,
                CornerRadius::same(8),
                Stroke::new(1.0, vis.icon.gamma_multiply(0.45)),
                StrokeKind::Inside,
            );
        }
        if let Some(icon) = node.icon.as_deref() {
            paint_folder_icon(ui, badge_rect.center(), 18.0, icon, vis.emoji_on_icon);
        } else {
            paint_icon(p, badge_rect.shrink(8.0), Icon::Folder, vis.icon);
        }

        // Right Open indicator on non-compact widths + More menu button
        let compact_list = list_w < 460.0;
        let text_right = if compact_list {
            more_rect.left() - 8.0
        } else {
            let open_rect = Rect::from_center_size(
                pos2(more_rect.left() - 8.0 - 25.0, rect.center().y),
                Vec2::new(50.0, 26.0),
            );
            let pill_fill = crate::motion::lerp_color(vis.soft_fill, vis.fill, active_t);
            let pill_fg = crate::motion::lerp_color(vis.selected_text, vis.on_icon, active_t);
            p.rect_filled(open_rect, CornerRadius::same(7), pill_fill);
            let open_g = p.layout_no_wrap("Open".to_string(), FontId::proportional(11.5), pill_fg);
            p.galley(
                pos2(
                    open_rect.center().x - open_g.size().x * 0.5,
                    open_rect.center().y - open_g.size().y * 0.5,
                ),
                open_g,
                pill_fg,
            );
            open_rect.left() - 10.0
        };

        let text_left = badge_rect.right() + 12.0;
        let text_w = (text_right - text_left).max(40.0);
        let sync_dot_size = crate::home::INLINE_SYNC_DOT_SIZE;
        let sync_dot_slot = sync_dot_size + 6.0;
        let title_w = (text_w - sync_dot_slot).max(20.0);
        let title_color = if has_color {
            crate::motion::lerp_color(t.text, vis.selected_text, 0.35 + 0.35 * active_t)
        } else {
            crate::motion::lerp_color(t.text, vis.selected_text, active_t * 0.65)
        };
        let title_galley = truncated_galley(ui, node.name(), 13.5, title_color, title_w);
        let sub_galley = truncated_galley(ui, &node.summary(), 11.0, t.text_muted, text_w);
        let stack_h = title_galley.size().y + 2.0 + sub_galley.size().y;
        let text_top = rect.center().y - stack_h * 0.5;
        let sync_dot_rect = Rect::from_center_size(
            pos2(
                text_left + sync_dot_size * 0.5,
                crate::home::inline_title_optical_center_y(&title_galley, text_top),
            ),
            Vec2::splat(sync_dot_size),
        );
        crate::home::paint_notebook_sync_dot(p, sync_dot_rect, sync_status, t);
        p.galley(
            pos2(text_left + sync_dot_slot, text_top),
            title_galley.clone(),
            title_color,
        );
        p.galley(
            pos2(text_left, text_top + title_galley.size().y + 2.0),
            sub_galley,
            t.text_muted,
        );

        let _ = paint_more_slot(
            ui,
            MoreSlot {
                rect: more_rect,
                radius: 6,
                id: more_id,
                visible: true,
                hovered: more.hovered() || menu_open,
            },
            t,
        );
    }

    let menu_w = 252.0_f32.min((ui.ctx().content_rect().width() - 24.0).max(150.0));
    egui::Popup::menu(&more)
        .width(menu_w)
        .show(|ui| folder_menu_contents(ui, node, tree, can_add, t, actions));
    egui::Popup::context_menu(&resp)
        .width(menu_w)
        .show(|ui| folder_menu_contents(ui, node, tree, can_add, t, actions));

    let (sync_label, _, _, _) = crate::account_modal::notebook_status_badge_style(sync_status, t);
    if !more.clicked()
        && resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Open {}\nSync status: {sync_label}",
                display_folder_path(&node.path)
            ))
            .clicked()
    {
        actions.push(LibraryAction::Navigate(LibraryScope::Folder(
            node.path.clone(),
        )));
    }
    rect
}

fn draw_new_folder_list_row(
    ui: &mut egui::Ui,
    list_w: f32,
    parent_path: &str,
    t: &Tokens,
    actions: &mut Vec<LibraryAction>,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(list_w, 46.0), Sense::click());
    let id = ui
        .scope_id()
        .with(("new_folder_list_row", parent_path.to_lowercase()));
    let drag_over = resp.dnd_hover_payload::<NotebookDragPayload>().is_some();
    if let Some(payload) = resp.dnd_release_payload::<NotebookDragPayload>() {
        actions.push(LibraryAction::NewFolder {
            parent: parent_path.to_string(),
            move_notebook: Some(payload.index),
        });
    }

    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered());
        let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("dnd"), drag_over);
        let active_t = hover_t.max(drag_t);
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            crate::motion::lerp_color(t.panel_bg, t.accent_soft, active_t),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(
                crate::motion::lerp_f32(1.0, 1.4, active_t),
                crate::motion::lerp_color(t.border, t.accent, active_t),
            ),
            StrokeKind::Inside,
        );
        let ir =
            Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(16.0));
        paint_icon(p, ir, Icon::FolderPlus, t.accent_icon_fg());
        let g = p.layout_no_wrap(
            "New Folder...".to_string(),
            FontId::proportional(13.0),
            t.accent,
        );
        p.galley(
            pos2(ir.right() + 10.0, rect.center().y - g.size().y * 0.5),
            g,
            t.accent,
        );
    }
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Create a new folder. Drop a notebook here to file it in a new folder.")
        .clicked()
    {
        actions.push(LibraryAction::NewFolder {
            parent: parent_path.to_string(),
            move_notebook: None,
        });
    }
}

// ---------------------------------------------------------------------------
// Notebook folder picker (New Notebook & Notebook Settings dialogs)
// ---------------------------------------------------------------------------

/// Mutable drafts edited by [`commit_pending_picker_folder`] and inline folder pickers.
pub(crate) struct FolderPickerDrafts<'a> {
    pub(crate) folder: &'a mut String,
    pub(crate) new_open: &'a mut bool,
    pub(crate) new_name: &'a mut String,
}

/// Applies any valid pending inline "New Folder" text if the user submits the
/// enclosing notebook dialog directly without pressing "Add" first.
pub(crate) fn commit_pending_picker_folder(
    known_folders: &[String],
    drafts: FolderPickerDrafts<'_>,
) {
    let FolderPickerDrafts {
        folder,
        new_open,
        new_name,
    } = drafts;
    if *new_open && let Ok(path) = validate_folder_name(new_name, folder, known_folders, None) {
        *folder = path;
    }
    *new_open = false;
    new_name.clear();
}

pub(crate) fn picker_option_row(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_color: Option<Color32>,
    label: &str,
    depth: usize,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), hovered);
        let press_t = crate::motion::press_factor(ui.ctx(), resp.id.with("prs"), pressed);
        let sel_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
        let p = ui.painter();
        let rest_fill = crate::motion::lerp_color(
            Color32::TRANSPARENT,
            t.border.gamma_multiply(0.45),
            (hov_t + press_t * 0.35).clamp(0.0, 1.0),
        );
        let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, sel_t);
        if fill.a() > 0 {
            p.rect_filled(rect, CornerRadius::same(5), fill);
        }
        let fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let icon_fg = icon_color
            .unwrap_or_else(|| crate::motion::lerp_color(t.icon_fg, t.accent_icon_fg(), sel_t));
        let x = rect.left() + 8.0 + depth as f32 * INDENT;
        let icon_rect = Rect::from_center_size(pos2(x + 7.0, rect.center().y), Vec2::splat(14.0));
        paint_icon(p, icon_rect, icon, icon_fg);
        let max_w = rect.right() - 24.0 - (x + 20.0);
        let galley = truncated_galley(ui, label, 12.0, fg, max_w);
        p.galley(
            pos2(x + 20.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        if sel_t > 0.01 {
            let check = Rect::from_center_size(
                pos2(rect.right() - 12.0, rect.center().y),
                Vec2::splat(13.0),
            );
            paint_icon(
                p,
                check,
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn draw_inline_new_folder(
    ui: &mut egui::Ui,
    options: &[String],
    folder: &mut String,
    new_open: &mut bool,
    new_name: &mut String,
    t: &Tokens,
) {
    let validation = validate_folder_name(new_name, folder, options, None);
    ui.add_space(6.0);
    let hint = if folder.is_empty() {
        "New folder name".to_string()
    } else {
        format!("New folder inside {}", folder_leaf(folder))
    };
    let avail_w = ui.available_width();
    let stack_actions = avail_w < 340.0;
    let input_w = if stack_actions {
        avail_w.max(120.0)
    } else {
        (avail_w - 126.0).clamp(120.0, 220.0)
    };
    let draw_edit = |ui: &mut egui::Ui, w: f32, new_name: &mut String| {
        let edit = ui.add_sized(
            [w, 28.0],
            egui::TextEdit::singleline(new_name)
                .id(egui::Id::unique("papercraft_inline_new_folder_input"))
                .hint_text(hint)
                .char_limit(MAX_FOLDER_NAME_CHARS)
                .margin(egui::Margin::symmetric(8, 2))
                .align(egui::Align2::LEFT_CENTER),
        );
        crate::record_text_edit_snapshot(ui.ctx(), &edit, new_name, false, false);
        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    };
    let add_btn_id = ui.make_persistent_id("inline_new_folder_add_btn");
    let draw_action_btns = |ui: &mut egui::Ui,
                            enter: bool,
                            folder: &mut String,
                            new_open: &mut bool,
                            new_name: &mut String| {
        let add = crate::icons::compact_icon_button_rejectable(
            ui,
            Icon::Check,
            Some("Add"),
            true,
            validation.is_ok(),
            crate::icons::RejectClickOptions {
                allow_reject_click: true,
                explicit_id: Some(add_btn_id),
            },
            t,
        )
        .on_hover_text(if validation.is_ok() {
            "Use this new folder for the notebook"
        } else {
            "Enter a valid, unique folder name"
        });
        if add.clicked() || (enter && !new_name.trim().is_empty()) {
            if let Ok(path) = &validation {
                crate::motion::clear_reject_shake(ui.ctx(), add_btn_id);
                *folder = path.clone();
                *new_open = false;
                new_name.clear();
            } else {
                crate::motion::trigger_reject_shake(ui.ctx(), add_btn_id);
            }
        }
        if compact_icon_button(ui, Icon::Close, Some("Cancel"), false, true, t).clicked() {
            crate::motion::clear_reject_shake(ui.ctx(), add_btn_id);
            *new_open = false;
            new_name.clear();
        }
    };
    if stack_actions {
        let enter = draw_edit(ui, input_w, new_name);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            draw_action_btns(ui, enter, folder, new_open, new_name);
        });
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let enter = draw_edit(ui, input_w, new_name);
            draw_action_btns(ui, enter, folder, new_open, new_name);
        });
    }
    if let Err(message) = &validation
        && !new_name.trim().is_empty()
    {
        ui.label(RichText::new(message).size(11.0).color(t.danger_fg));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn folder_navigation_uses_new_open_and_closed_art_only_in_sidebar() {
        assert_eq!(
            folder_nav_icon(NavMode::Sidebar, false),
            Icon::FolderSidebar
        );
        assert_eq!(
            folder_nav_icon(NavMode::Sidebar, true),
            Icon::FolderSidebarOpen
        );
        assert_eq!(folder_nav_icon(NavMode::Popup, false), Icon::Folder);
        assert_eq!(folder_nav_icon(NavMode::Popup, true), Icon::FolderOpen);
    }

    #[test]
    fn folder_path_helpers_handle_nesting_case_and_hostile_input() {
        assert_eq!(folder_parent("School/Math/Calc"), "School/Math");
        assert_eq!(folder_parent("School"), "");
        assert_eq!(folder_leaf("School/Math"), "Math");
        assert_eq!(folder_depth(""), 0);
        assert_eq!(folder_depth("A/B/C"), 3);
        assert_eq!(join_folder("", "Work"), "Work");
        assert_eq!(join_folder("Work", "Q1"), "Work/Q1");
        assert!(path_within("school/math", "School"));
        assert!(path_within("School", "school"));
        assert!(!path_within("Schoolwork", "School"));
        assert!(!path_within("", "School"));
        assert!(!path_within("School", ""));
        // Multi-byte names never panic on slicing.
        assert!(!path_within("Ünï/x", "Ün"));
        assert!(path_within("Ünï/x", "Ünï"));
        assert!(path_within("Estudos 📚/Atenção 🩷", "Estudos 📚"));
        assert!(!path_within("Estudos 📚/Atenção 🩷", "Estudos"));
    }

    #[test]
    fn folder_name_validation_explains_every_rejection() {
        let existing = vec!["School".to_string(), "School/Math".to_string()];
        assert_eq!(
            validate_folder_name(" Physics ", "School", &existing, None),
            Ok("School/Physics".to_string())
        );
        assert!(validate_folder_name("   ", "", &existing, None).is_err());
        assert!(validate_folder_name("a/b", "", &existing, None).is_err());
        assert!(validate_folder_name("..", "", &existing, None).is_err());
        assert_eq!(
            validate_folder_name(" Estudos 📚 – Atenção ", "Escola", &existing, None),
            Ok("Escola/Estudos 📚 – Atenção".to_string())
        );
        assert!(validate_folder_name(&"x".repeat(49), "", &existing, None).is_err());
        let dup = validate_folder_name("math", "School", &existing, None);
        assert!(dup.is_err_and(|msg| msg.contains("already exists")));
        // Renaming a folder to a different case of its own name is allowed.
        assert_eq!(
            validate_folder_name("MATH", "School", &existing, Some("School/Math")),
            Ok("School/MATH".to_string())
        );
        let deep = (0..MAX_FOLDER_DEPTH)
            .map(|i| format!("L{i}"))
            .collect::<Vec<_>>()
            .join("/");
        assert!(validate_folder_name("Too deep", &deep, &existing, None).is_err());
    }

    #[test]
    fn scope_round_trips_and_opening_a_folder_reveals_it_in_the_tree() {
        let mut app = PaperCraftApp::default();
        for scope in [
            LibraryScope::All,
            LibraryScope::Favorites,
            LibraryScope::Unfiled,
            LibraryScope::Trash,
            LibraryScope::Folder("School/Math".to_string()),
            LibraryScope::Tag("exam".to_string()),
        ] {
            set_scope(&mut app, scope.clone());
            assert_eq!(current_scope(&app), scope);
        }
        app.view.library_collapsed_folders = vec!["school".to_string(), "Work".to_string()];
        set_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        assert_eq!(app.view.library_collapsed_folders, vec!["Work".to_string()]);
    }

    #[test]
    fn folder_tree_orders_depth_first_and_counts_nested_notebooks() {
        let mut app = PaperCraftApp::default();
        for (title, folder) in [
            ("Calc", "School/Math"),
            ("Bio", "School"),
            ("Plan", "School Work"),
        ] {
            app.session
                .execute(
                    "notebook.create",
                    &json!({ "title": title, "folder_path": folder }),
                )
                .unwrap();
        }
        let tree = folder_tree(&app);
        let paths: Vec<&str> = tree.iter().map(|n| n.path.as_str()).collect();
        assert_eq!(paths, vec!["School", "School/Math", "School Work"]);
        assert_eq!(tree[0].total_notebooks, 2);
        assert_eq!(tree[0].direct_notebooks, 1);
        assert_eq!(tree[0].subfolders, 1);
        assert_eq!(tree[1].depth, 1);
        assert_eq!(subfolders_of(&tree, "School").len(), 1);
        assert_eq!(subfolders_of(&tree, "").len(), 2);
    }

    #[test]
    fn library_actions_move_favorite_and_collapse_through_commands() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Work" }))
            .unwrap();
        apply_library_action(
            &mut app,
            LibraryAction::MoveNotebook {
                index: 0,
                folder: "Work".to_string(),
            },
        );
        assert_eq!(app.session.notebooks[0].folder_path, "Work");
        apply_library_action(
            &mut app,
            LibraryAction::MoveNotebook {
                index: 0,
                folder: String::new(),
            },
        );
        assert_eq!(app.session.notebooks[0].folder_path, "");
        apply_library_action(&mut app, LibraryAction::FavoriteNotebook(0));
        assert!(app.session.notebooks[0].favorite);
        // Out-of-range indices are ignored.
        apply_library_action(
            &mut app,
            LibraryAction::MoveNotebook {
                index: 99,
                folder: "Work".to_string(),
            },
        );
        apply_library_action(&mut app, LibraryAction::ToggleCollapse("Work".to_string()));
        assert!(is_collapsed(&app, "work"));
        apply_library_action(&mut app, LibraryAction::ToggleCollapse("WORK".to_string()));
        assert!(!is_collapsed(&app, "Work"));
        apply_library_action(&mut app, LibraryAction::TrashNotebook(0));
        assert_eq!(
            app.view.active_modal,
            Some(ActiveModal::ConfirmDeleteNotebook)
        );
        assert!(app.view.pending_delete_notebook.is_some());
    }

    #[test]
    fn tag_actions_and_right_click_popup_change_color_and_open_modal() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Study Notes", "tags": ["example", "test"] }),
            )
            .unwrap();
        let teal = Color::from_hex("#0D9488").unwrap();
        apply_library_action(
            &mut app,
            LibraryAction::SetTagColor {
                tag: "example".to_string(),
                color: Some(teal),
            },
        );
        assert_eq!(app.session.prefs.tag_color("example"), Some(teal));

        apply_library_action(
            &mut app,
            LibraryAction::SetTagColor {
                tag: "example".to_string(),
                color: None,
            },
        );
        assert_eq!(app.session.prefs.tag_color("example"), None);

        // Right-clicking a tag row in the sidebar opens the tag popup with Quick Color and Tag Color...
        let ctx = egui::Context::default();
        let viewport = Vec2::new(320.0, 600.0);
        let t = Tokens::light();
        let mut tag_pos = None;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape
                    && text.galley.text() == "example"
                {
                    tag_pos = Some(text.visual_bounding_rect().center());
                }
            }
            out.drop_without_applying_deltas();
        }
        let pos = tag_pos.expect("expected 'example' tag row in sidebar");

        // Secondary click (right-click) opens the context menu popup.
        let mut popup_texts = Vec::new();
        let mut tag_color_item_pos = None;
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
            });
            popup_texts.clear();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(txt) => {
                        out.push((txt.galley.text().to_string(), txt.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut popup_texts);
            }
            if let Some((_, r)) = popup_texts.iter().find(|(txt, _)| txt == "Tag Color...") {
                tag_color_item_pos = Some(r.center());
            }
            out.drop_without_applying_deltas();
        }
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Open"));
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Tag Color..."));
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Quick Color"));

        // Clicking "Tag Color..." opens ActiveModal::TagColor for "example" and closes the popup.
        let click_pos = tag_color_item_pos.expect("Tag Color... item rect");
        for (pressed, time) in [(true, 0.20), (false, 0.25)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
            });
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::TagColor));
        assert_eq!(app.view.tag_dialog_target, "example");
        assert!(!egui::Popup::is_any_open(&ctx));
    }

    #[test]
    fn home_sidebar_footer_items_share_one_visual_center() {
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            let ctx = egui::Context::default();
            let t = Tokens::dark();
            let mut viewports = egui::ViewportIdMap::default();
            viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(ppp),
                    ..Default::default()
                },
            );
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(260.0, 800.0),
                    )),
                    viewports,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(260.0);
                    draw_sidebar_footer(ui, &t);
                },
            );
            fn collect(shape: &egui::Shape, centers: &mut Vec<f32>) {
                match shape {
                    egui::Shape::Text(s) => {
                        centers.push(s.pos.y + s.galley.mesh_bounds.center().y);
                    }
                    egui::Shape::Mesh(_) => {
                        centers.push(shape.visual_bounding_rect().center().y);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect(item, centers);
                        }
                    }
                    _ => {}
                }
            }
            let mut centers = Vec::new();
            for clipped in &out.shapes {
                collect(&clipped.shape, &mut centers);
            }
            out.drop_without_applying_deltas();

            assert_eq!(
                centers.len(),
                4,
                "expected two text labels and two icons in the footer"
            );
            for center in &centers {
                assert!(
                    (center - centers[0]).abs() <= 0.01,
                    "footer item centers must match at ppp={ppp}: {centers:?}"
                );
            }
        }
    }

    #[test]
    fn home_sidebar_footer_shows_website_and_community_links_and_version_only_in_sidebar_mode() {
        let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let opened_hook = std::sync::Arc::clone(&opened);
        let hooks = crate::PlatformHooks {
            open_url: Some(Box::new(move |url| {
                opened_hook.lock().unwrap().push(url.to_string());
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let expected_version = crate::display_version_label();
        assert_eq!(
            expected_version,
            papercraft_doc::format_release_version(env!("CARGO_PKG_VERSION"))
        );

        let mut sidebar_rect = Rect::NOTHING;
        let mut website_rect = None;
        let mut version_rect = None;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                sidebar_rect = crate::home::show_inner(&mut app, ui)
                    .sidebar_rect
                    .expect("Home sidebar visible at 1280px");
            });
            fn find_texts(
                shape: &egui::Shape,
                website_rect: &mut Option<Rect>,
                version_rect: &mut Option<Rect>,
                expected_version: &str,
            ) {
                match shape {
                    egui::Shape::Text(text) => {
                        let s = text.galley.text();
                        if s == "papercraft.ink" {
                            *website_rect = Some(text.visual_bounding_rect());
                        } else if s == expected_version {
                            *version_rect = Some(text.visual_bounding_rect());
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            find_texts(item, website_rect, version_rect, expected_version);
                        }
                    }
                    _ => {}
                }
            }
            website_rect = None;
            version_rect = None;
            for clipped in &out.shapes {
                find_texts(
                    &clipped.shape,
                    &mut website_rect,
                    &mut version_rect,
                    &expected_version,
                );
            }
            out.drop_without_applying_deltas();
        }

        let site_r = website_rect.expect("expected website link in Home sidebar footer");
        let ver_r = version_rect.expect("expected version label in Home sidebar footer");
        assert!(sidebar_rect.contains(site_r.center()));
        assert!(sidebar_rect.contains(ver_r.center()));
        assert!(site_r.right() < ver_r.left());
        assert!((site_r.center().y - ver_r.center().y).abs() <= 2.0);
        assert!(sidebar_rect.bottom() - site_r.bottom() <= 12.0);

        // The community icon sits between the website label and the version label.
        let community_center = pos2(
            site_r.right() + SIDEBAR_FOOTER_SOCIAL_GAP + SIDEBAR_FOOTER_ICON_DIM * 0.5,
            site_r.center().y,
        );
        assert!(site_r.right() < community_center.x - SIDEBAR_FOOTER_ICON_DIM * 0.5);
        assert!(community_center.x + SIDEBAR_FOOTER_ICON_DIM * 0.5 < ver_r.left());
        assert!(sidebar_rect.contains(community_center));

        let click_pos = site_r.center();
        for (pressed, time) in [(true, 0.05), (false, 0.10)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                let _ = crate::home::show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            *opened.lock().unwrap(),
            vec![crate::WEBSITE_URL.to_string()]
        );

        // Clicking the community icon opens the official invite without touching the website URL.
        for (pressed, time) in [(true, 0.15), (false, 0.20)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(community_center),
                    egui::Event::PointerButton {
                        pos: community_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                let _ = crate::home::show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            *opened.lock().unwrap(),
            vec![
                crate::WEBSITE_URL.to_string(),
                crate::COMMUNITY_URL.to_string()
            ]
        );

        // Popup mode (narrow Browse menu) and Editor screen must not show the Home sidebar footer.
        let t = Tokens::light();
        let popup_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(320.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                draw_library_nav(&mut app, ui, &t, NavMode::Popup);
            },
        );
        let mut popup_site = None;
        let mut popup_ver = None;
        fn find_popup(
            shape: &egui::Shape,
            site: &mut Option<Rect>,
            ver: &mut Option<Rect>,
            expected_version: &str,
        ) {
            match shape {
                egui::Shape::Text(text) => {
                    let s = text.galley.text();
                    if s == "papercraft.ink" {
                        *site = Some(text.visual_bounding_rect());
                    } else if s == expected_version {
                        *ver = Some(text.visual_bounding_rect());
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_popup(item, site, ver, expected_version);
                    }
                }
                _ => {}
            }
        }
        for clipped in &popup_out.shapes {
            find_popup(
                &clipped.shape,
                &mut popup_site,
                &mut popup_ver,
                &expected_version,
            );
        }
        popup_out.drop_without_applying_deltas();
        assert!(
            popup_site.is_none(),
            "Browse popup must omit website footer"
        );
        assert!(popup_ver.is_none(), "Browse popup must omit version footer");

        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let mut editor_site = None;
        let mut editor_ver = None;
        for _ in 0..2 {
            let editor_out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    app.show_ui(ui);
                },
            );
            editor_site = None;
            editor_ver = None;
            for clipped in &editor_out.shapes {
                find_popup(
                    &clipped.shape,
                    &mut editor_site,
                    &mut editor_ver,
                    &expected_version,
                );
            }
            editor_out.drop_without_applying_deltas();
        }
        assert!(
            editor_site.is_none(),
            "Editor must omit Home website footer"
        );
        assert!(editor_ver.is_none(), "Editor must omit Home version footer");
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    #[test]
    fn home_sidebar_update_notice_renders_above_footer_and_opens_modal() {
        use papercraft_updater::{
            AppId, AssetFormat, AvailableUpdate, InstallCapability, PlatformAsset, SemVer,
            StagedUpdate, UpdateStatus,
        };

        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let update = AvailableUpdate {
            app: AppId::PaperCraft,
            current_version: SemVer::parse("0.2.0").unwrap(),
            version: SemVer::parse("0.3.0").unwrap(),
            tag: "v0.3.0".to_string(),
            release_url: "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.3.0".to_string(),
            published_at: "2026-11-24T16:40:00Z".to_string(),
            notes: "Bug fixes".to_string(),
            platform: "windows-x86_64".to_string(),
            asset: PlatformAsset {
                file_name: "papercraft-windows-x86_64.exe".to_string(),
                url: "https://github.com/Alyx-Labs/papercraft/releases/download/v0.3.0/papercraft-windows-x86_64.exe".to_string(),
                sha256: "0".repeat(64),
                size_bytes: 20_000_000,
                format: AssetFormat::Exe,
            },
            capability: InstallCapability::Supported {
                target_path: std::path::PathBuf::from("papercraft.exe"),
                staging_dir: std::env::temp_dir(),
            },
            install_channel: papercraft_updater::InstallChannel::Portable,
            is_custom_feed: false,
        };

        let find_rect = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<Rect> {
            fn visit(shape: &egui::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == needle => {
                        Some(text.visual_bounding_rect())
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, needle))
        };

        // 1. Available notice renders in Sidebar below Folders and above website footer, and opens modal on click.
        let avail_spec =
            sidebar_update_notice_spec(&UpdateStatus::Available(Box::new(update.clone())))
                .expect("Available status should build sidebar notice");
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(SIDEBAR_WIDTH, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    draw_library_nav_with_notice(
                        &mut app,
                        ui,
                        &t,
                        NavMode::Sidebar,
                        Some(&avail_spec),
                    );
                },
            );
            shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
        }
        let folders_r = find_rect(&shapes, "Folders").expect("Folders header visible");
        let notice_title_r = find_rect(&shapes, "Update available").expect("Update notice title");
        let notice_badge_r = find_rect(&shapes, "v0.3.0").expect("Update notice badge");
        let site_r = find_rect(&shapes, "papercraft.ink").expect("Website footer visible");
        assert!(folders_r.bottom() < notice_title_r.top());
        assert!(notice_title_r.right() < notice_badge_r.left());
        assert!(notice_title_r.bottom() < site_r.top());

        let click_pos = notice_title_r.center();
        for (pressed, time) in [(true, 0.05), (false, 0.10)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(SIDEBAR_WIDTH, 700.0),
                    )),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    draw_library_nav_with_notice(
                        &mut app,
                        ui,
                        &t,
                        NavMode::Sidebar,
                        Some(&avail_spec),
                    );
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::AppUpdate));

        // 2. Downloading and ReadyToInstall specs render cleanly, and Popup mode omits the notice.
        let dl_spec = sidebar_update_notice_spec(&UpdateStatus::Downloading {
            update: Box::new(update.clone()),
            downloaded_bytes: 10_000_000,
            total_bytes: 20_000_000,
        })
        .expect("Downloading status should build sidebar notice");
        let dl_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(SIDEBAR_WIDTH, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                draw_library_nav_with_notice(&mut app, ui, &t, NavMode::Sidebar, Some(&dl_spec));
            },
        );
        assert!(find_rect(&dl_out.shapes, "Downloading update...").is_some());
        assert!(find_rect(&dl_out.shapes, "50%").is_some());
        dl_out.drop_without_applying_deltas();

        let ready_spec = sidebar_update_notice_spec(&UpdateStatus::ReadyToInstall {
            update: Box::new(update),
            staged: StagedUpdate {
                app: AppId::PaperCraft,
                version: SemVer::parse("0.3.0").unwrap(),
                staged_path: std::path::PathBuf::from("staged.exe"),
                target_path: std::path::PathBuf::from("papercraft.exe"),
                format: AssetFormat::Exe,
                sha256: "0".repeat(64),
            },
        })
        .expect("ReadyToInstall status should build sidebar notice");
        let ready_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(SIDEBAR_WIDTH, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                draw_library_nav_with_notice(&mut app, ui, &t, NavMode::Sidebar, Some(&ready_spec));
            },
        );
        assert!(find_rect(&ready_out.shapes, "Update ready").is_some());
        ready_out.drop_without_applying_deltas();

        let popup_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(320.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                draw_library_nav_with_notice(&mut app, ui, &t, NavMode::Popup, Some(&avail_spec));
            },
        );
        assert!(find_rect(&popup_out.shapes, "Update available").is_none());
        popup_out.drop_without_applying_deltas();
    }

    #[test]
    fn custom_folder_tile_palette_tints_rest_state_while_neutral_uses_theme() {
        let green = Color::from_rgba8(0x0D, 0x94, 0x88, 0xFF);
        let pink = Color::from_hex("#E11D48").unwrap();
        for (base_theme, t) in [
            (papercraft_doc::UiTheme::Light, Tokens::light()),
            (papercraft_doc::UiTheme::Dark, Tokens::dark()),
        ] {
            // Default uncolored folders always tint with the exact active theme accent.
            assert_eq!(folder_card_tint(None, &t), Some(t.accent));

            // Custom folder color resolves to the faithful user color, not a theme-darkened tint.
            let custom_vis = folder_visual_colors(Some(green), &t);
            assert_eq!(custom_vis.fill, to_color32(green));
            assert_eq!(folder_card_tint(Some(green), &t), Some(custom_vis.fill));

            // Infinite Theme accent tints default uncolored folders to harmonize with the theme.
            let inf_t = Tokens::for_theme_with_infinite(
                base_theme,
                papercraft_doc::InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(pink),
                    tint_intensity: 100.0,
                    ..papercraft_doc::InfiniteThemeConfig::default()
                },
            );
            assert_eq!(folder_card_tint(None, &inf_t), Some(inf_t.accent));
        }
    }

    #[test]
    fn pastel_folder_colors_stay_faithful_and_legible_across_themes() {
        let light = Tokens::light();
        let dark = Tokens::dark();
        let inf_light = Tokens::for_theme_with_infinite(
            papercraft_doc::UiTheme::Light,
            papercraft_doc::InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#7C3AED").unwrap()),
                tint_intensity: 100.0,
                ..papercraft_doc::InfiniteThemeConfig::default()
            },
        );
        let swatches = [
            "#FBCFE8", "#A7F3D0", "#FEF08A", "#BAE6FD", "#DDD6FE", "#FED7AA", "#FCE7F3", "#FFFFFF",
        ];
        for hex in swatches {
            let c = Color::from_hex(hex).unwrap();
            let c32 = to_color32(c);
            for (label, t) in [
                ("light", &light),
                ("dark", &dark),
                ("infinite-light", &inf_light),
            ] {
                let vis = folder_visual_colors(Some(c), t);
                assert_eq!(
                    vis.fill, c32,
                    "{label} {hex}: vis.fill should keep exact user color"
                );
                assert_eq!(
                    folder_card_tint(Some(c), t),
                    Some(c32),
                    "{label} {hex}: folder_card_tint should keep exact user color"
                );
                let icon_cr = crate::theme::wcag_contrast(vis.icon, t.toolbar_bg);
                assert!(
                    icon_cr >= 1.85,
                    "{label} {hex}: vis.icon contrast {icon_cr:.2} < 1.85 against {:?}",
                    t.toolbar_bg
                );
                if !t.is_dark {
                    let icon_ok_l = papercraft_color::oklch_lightness(color32_to_doc(vis.icon));
                    assert!(
                        icon_ok_l >= 0.70,
                        "{label} {hex}: vis.icon OKLCH lightness {icon_ok_l:.3} darkened below 0.70"
                    );
                }
                let text_cr = crate::theme::wcag_contrast(vis.selected_text, vis.soft_fill);
                assert!(
                    text_cr >= 4.5,
                    "{label} {hex}: selected_text contrast {text_cr:.2} < 4.5 against soft_fill"
                );
                let on_icon_cr = crate::theme::wcag_contrast(vis.on_icon, vis.fill);
                assert!(
                    on_icon_cr >= 4.5,
                    "{label} {hex}: on_icon contrast {on_icon_cr:.2} < 4.5 against fill"
                );
                let emoji_cr = crate::theme::wcag_contrast(vis.emoji_on_icon, vis.fill);
                assert!(
                    emoji_cr >= 3.5,
                    "{label} {hex}: emoji_on_icon contrast {emoji_cr:.2} < 3.5 against fill"
                );
            }
        }

        for &(name, hex) in FOLDER_COLOR_PRESETS {
            let c = Color::from_hex(hex).unwrap();
            let vis = folder_visual_colors(Some(c), &light);
            assert_eq!(
                vis.icon, vis.fill,
                "preset {name} ({hex}) should pass through unchanged on Light theme"
            );
        }
    }

    #[test]
    fn folder_context_menu_uses_quick_color_without_folder_color_button() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        app.session
            .execute("library.folder.create", &json!({ "path": "Studies" }))
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(320.0, 600.0);
        let t = Tokens::light();
        let mut folder_pos = None;
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape
                    && text.galley.text() == "Studies"
                {
                    folder_pos = Some(text.visual_bounding_rect().center());
                }
            }
            out.drop_without_applying_deltas();
        }
        let pos = folder_pos.expect("expected 'Studies' folder row in sidebar");

        let mut popup_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            popup_texts.clear();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(txt) => {
                        out.push((txt.galley.text().to_string(), txt.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut popup_texts);
            }
            out.drop_without_applying_deltas();
        }
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Open"));
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Quick Color"));
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Delete Folder..."));
        assert!(
            !popup_texts.iter().any(|(txt, _)| txt == "Folder Color..."),
            "redundant Folder Color... button should not appear alongside Quick Color"
        );
    }

    #[test]
    fn home_sidebar_uses_larger_grouped_structure_and_trash_divider() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        for t in [Tokens::light(), Tokens::dark()] {
            let mut shapes = Vec::new();
            let mut sidebar_rect = Rect::NOTHING;
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(
                            ui.ctx(),
                            if t.is_dark {
                                papercraft_doc::UiTheme::Dark
                            } else {
                                papercraft_doc::UiTheme::Light
                            },
                        );
                        sidebar_rect = show_sidebar_panel_in(&mut app, ui, &t, viewport.x);
                    },
                );
                shapes = std::mem::take(&mut out.shapes);
                out.drop_without_applying_deltas();
            }

            let mut label_rects: Vec<(String, Rect, f32)> = Vec::new();
            fn collect_labels(shape: &egui::Shape, out: &mut Vec<(String, Rect, f32)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let font_size = text
                            .galley
                            .job
                            .sections
                            .first()
                            .map_or(0.0, |s| s.format.font_id.size);
                        out.push((
                            text.galley.text().to_string(),
                            text.visual_bounding_rect(),
                            font_size,
                        ));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_labels(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &shapes {
                collect_labels(&clipped.shape, &mut label_rects);
            }

            let find_top = |needle: &str| -> (Rect, f32) {
                label_rects
                    .iter()
                    .find(|(txt, r, _)| txt == needle && sidebar_rect.contains(r.center()))
                    .map(|(_, r, sz)| (*r, *sz))
                    .unwrap_or_else(|| panic!("missing sidebar text '{needle}'"))
            };
            let mut library_matches: Vec<(Rect, f32)> = label_rects
                .iter()
                .filter(|(txt, r, _)| txt == "Library" && sidebar_rect.contains(r.center()))
                .map(|(_, r, sz)| (*r, *sz))
                .collect();
            library_matches.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()));
            assert!(
                library_matches.len() >= 2,
                "expected both bold sidebar heading 'Library' and primary nav item 'Library'"
            );
            let (heading_r, heading_sz) = library_matches[0];
            let (lib_row_r, lib_row_sz) = library_matches[1];
            let (fav_r, _) = find_top("Favorites");
            let (unfiled_r, _) = find_top("Unfiled");
            let (trash_r, _) = find_top("Trash");
            let (folders_hdr_r, _) = find_top("Folders");
            let (projects_r, projects_sz) = find_top("Projects");

            assert!(heading_sz >= 20.0, "expected prominent sidebar heading");
            assert!(lib_row_sz >= 14.0, "expected larger primary nav font");
            assert!(projects_sz >= 13.0, "expected larger tree item font");
            assert!(heading_r.bottom() < lib_row_r.top());
            assert!(lib_row_r.bottom() < fav_r.top());
            assert!(fav_r.bottom() < unfiled_r.top());
            // Hairline divider creates extra visual gap between Unfiled and Trash
            assert!(
                trash_r.top() - unfiled_r.bottom() > fav_r.top() - lib_row_r.bottom(),
                "expected divider spacing separating Trash from Unfiled"
            );
            assert!(trash_r.bottom() < folders_hdr_r.top());
            assert!(folders_hdr_r.bottom() < projects_r.top());
            const {
                assert!(PRIMARY_ROW_HEIGHT >= 40.0);
                assert!(TREE_ROW_HEIGHT >= 34.0);
            }

            fn has_full_panel_stroke(shape: &egui::Shape, panel: Rect, border: Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r)
                        if r.stroke.width > 0.0
                            && r.stroke.color == border
                            && (r.rect.width() - panel.width()).abs() <= 1.0
                            && (r.rect.height() - panel.height()).abs() <= 1.0 =>
                    {
                        true
                    }
                    egui::Shape::Vec(items) => items
                        .iter()
                        .any(|item| has_full_panel_stroke(item, panel, border)),
                    _ => false,
                }
            }
            fn has_vertical_inner_edge(shape: &egui::Shape, panel: Rect) -> bool {
                match shape {
                    egui::Shape::LineSegment { points, .. } => {
                        let expected_x = panel.right() - 0.5;
                        points
                            .iter()
                            .all(|point| (point.x - expected_x).abs() <= 0.1)
                            && (points[0].y - points[1].y).abs() >= panel.height() - 1.0
                    }
                    egui::Shape::Vec(items) => items
                        .iter()
                        .any(|item| has_vertical_inner_edge(item, panel)),
                    _ => false,
                }
            }
            assert!(
                !shapes.iter().any(|clipped| has_full_panel_stroke(
                    &clipped.shape,
                    sidebar_rect,
                    t.border
                )),
                "Home sidebar must not draw a full border or a horizontal toolbar seam"
            );
            assert!(
                shapes
                    .iter()
                    .any(|clipped| has_vertical_inner_edge(&clipped.shape, sidebar_rect)),
                "Home sidebar must keep the same canvas-facing vertical divider as Pages"
            );
        }
    }

    #[test]
    fn folder_tile_and_list_row_render_plain_sync_dots() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};
        use papercraft_sync::EntitySyncStatus;

        let pink = Color::from_hex("#E11D48").unwrap();
        let node = FolderNode {
            path: "test".to_string(),
            depth: 0,
            subfolders: 2,
            direct_notebooks: 5,
            total_notebooks: 5,
            color: None,
            icon: None,
        };
        let ctx = egui::Context::default();

        for base_theme in [UiTheme::Light, UiTheme::Dark] {
            let inf_cfg = InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(pink),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            };
            let t = Tokens::for_theme_with_infinite(base_theme, inf_cfg);
            for status in [
                EntitySyncStatus::LocalOnly,
                EntitySyncStatus::PendingPush,
                EntitySyncStatus::Synced,
                EntitySyncStatus::SyncError,
            ] {
                let (_, expected_fg, expected_fill, expected_border) =
                    crate::account_modal::notebook_status_badge_style(status, &t);

                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(360.0, 400.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals_with_infinite(ui.ctx(), base_theme, inf_cfg);
                        let mut actions = Vec::new();
                        let tree = [node.clone()];
                        let card_spec = FolderCardDrawSpec {
                            node: &node,
                            tree: &tree,
                            sync_status: status,
                            tile_w: 240.0,
                            can_add: true,
                            touch_ergonomics: false,
                        };
                        draw_folder_tile(ui, &card_spec, &t, &mut actions);
                        draw_folder_list_row(
                            ui,
                            &node,
                            &tree,
                            status,
                            300.0,
                            true,
                            false,
                            &t,
                            &mut actions,
                        );
                    },
                );

                fn count_bordered_badges(
                    shape: &egui::Shape,
                    fill: Color32,
                    border: Color32,
                ) -> usize {
                    match shape {
                        egui::Shape::Rect(r)
                            if r.fill == fill
                                && r.stroke.color == border
                                && r.stroke.width >= 0.9
                                && (r.rect.width()
                                    - crate::home::INLINE_NOTEBOOK_SYNC_BADGE_SIZE)
                                    .abs()
                                    <= 0.5 =>
                        {
                            1
                        }
                        egui::Shape::Vec(items) => items
                            .iter()
                            .map(|item| count_bordered_badges(item, fill, border))
                            .sum(),
                        _ => 0,
                    }
                }
                fn count_sync_dots(shape: &egui::Shape, fg: Color32) -> usize {
                    match shape {
                        egui::Shape::Circle(c) if c.fill == fg && (c.radius - 3.5).abs() <= 0.5 => {
                            1
                        }
                        egui::Shape::Vec(items) => {
                            items.iter().map(|item| count_sync_dots(item, fg)).sum()
                        }
                        _ => 0,
                    }
                }

                let badge_count: usize = out
                    .shapes
                    .iter()
                    .map(|c| count_bordered_badges(&c.shape, expected_fill, expected_border))
                    .sum();
                assert_eq!(
                    badge_count, 0,
                    "neither folder grid tile nor folder list row should render a bordered sync icon badge for {status:?}"
                );
                let dot_count: usize = out
                    .shapes
                    .iter()
                    .map(|c| count_sync_dots(&c.shape, expected_fg))
                    .sum();
                assert_eq!(
                    dot_count, 2,
                    "both folder grid tile and folder list row must render a plain sync color dot for {status:?}"
                );
                out.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn folder_grid_card_shows_only_name_and_chevron_opens_same_context_menu() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(txt) => {
                        out.push((txt.galley.text().to_string(), txt.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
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
        fn has_caption_box(shape: &egui::Shape, caption: Rect) -> bool {
            match shape {
                egui::Shape::Rect(r)
                    if r.rect.width() >= caption.width() - 4.0
                        && r.rect.height() >= 36.0
                        && r.rect.height() <= caption.height() + 4.0
                        && (r.rect.top() - caption.top()).abs() <= 4.0
                        && r.fill.a() > 0 =>
                {
                    true
                }
                egui::Shape::Vec(items) => items.iter().any(|item| has_caption_box(item, caption)),
                _ => false,
            }
        }

        let node = FolderNode {
            path: "Untitled".to_string(),
            depth: 0,
            subfolders: 1,
            direct_notebooks: 3,
            total_notebooks: 3,
            color: Some(Color::from_hex("#EA580C").unwrap()),
            icon: None,
        };
        let t = Tokens::dark();
        let viewport = Vec2::new(360.0, 360.0);

        // 1) Render folder grid tile and verify ONLY the folder name is shown with no footer box.
        let ctx = egui::Context::default();
        let mut tile_rect = Rect::NOTHING;
        let mut title_rect = Rect::NOTHING;
        let mut actions = Vec::new();
        for _ in 0..2 {
            actions.clear();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let tree = [node.clone()];
                    tile_rect = draw_folder_tile(
                        ui,
                        &FolderCardDrawSpec {
                            node: &node,
                            tree: &tree,
                            sync_status: papercraft_sync::EntitySyncStatus::Synced,
                            tile_w: 240.0,
                            can_add: true,
                            touch_ergonomics: false,
                        },
                        &t,
                        &mut actions,
                    );
                },
            );
            let caption_rect = Rect::from_min_max(
                pos2(tile_rect.left(), tile_rect.bottom() - FOLDER_CAPTION_HEIGHT),
                tile_rect.max,
            );
            assert!(
                !out.shapes
                    .iter()
                    .any(|c| has_caption_box(&c.shape, caption_rect)),
                "folder grid card must be borderless with no bottom footer box"
            );
            let texts = collect_texts(&out.shapes);
            assert_eq!(
                texts.len(),
                1,
                "folder grid card must show ONLY the folder name, got {texts:?}"
            );
            assert_eq!(texts[0].0, "Untitled");
            title_rect = texts[0].1;
            assert!(caption_rect.contains(title_rect.center()));
            out.drop_without_applying_deltas();
        }

        // 2) Clicking the chevron opens the folder context menu without navigating into the folder.
        let chevron_pos = pos2(title_rect.right() + 14.0, title_rect.center().y);
        let mut chev_menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.1), (false, 0.15), (false, 0.2)] {
            actions.clear();
            let mut events = vec![egui::Event::PointerMoved(chevron_pos)];
            if time < 0.18 {
                events.push(egui::Event::PointerButton {
                    pos: chevron_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let tree = [node.clone()];
                    let _ = draw_folder_tile(
                        ui,
                        &FolderCardDrawSpec {
                            node: &node,
                            tree: &tree,
                            sync_status: papercraft_sync::EntitySyncStatus::Synced,
                            tile_w: 240.0,
                            can_add: true,
                            touch_ergonomics: false,
                        },
                        &t,
                        &mut actions,
                    );
                },
            );
            chev_menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            actions.is_empty(),
            "clicking folder chevron must not navigate into folder: {actions:?}"
        );
        for expected in [
            "Open",
            "New Subfolder...",
            "Edit Folder...",
            "Quick Color",
            "Move to",
            "Library (top level)",
            "Delete Folder...",
        ] {
            assert!(
                chev_menu_texts.iter().any(|(txt, _)| txt == expected),
                "expected chevron menu to contain '{expected}', got {chev_menu_texts:?}"
            );
        }
        assert!(
            !chev_menu_texts
                .iter()
                .any(|(txt, _)| txt == "Rename or Move..."),
            "old 'Rename or Move...' entry should be replaced by 'Edit Folder...' and 'Move to'"
        );

        // 3) Right-clicking the folder card opens the exact same menu items.
        let ctx_rc = egui::Context::default();
        // Warm up one frame so egui registers the folder tile rect before secondary press.
        let warm_out = ctx_rc.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(0.05),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                let tree = [node.clone()];
                let _ = draw_folder_tile(
                    ui,
                    &FolderCardDrawSpec {
                        node: &node,
                        tree: &tree,
                        sync_status: papercraft_sync::EntitySyncStatus::Synced,
                        tile_w: 240.0,
                        can_add: true,
                        touch_ergonomics: false,
                    },
                    &t,
                    &mut actions,
                );
            },
        );
        warm_out.drop_without_applying_deltas();
        let mut rc_menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.1), (false, 0.15), (false, 0.2)] {
            actions.clear();
            let mut events = vec![egui::Event::PointerMoved(tile_rect.center())];
            if time < 0.18 {
                events.push(egui::Event::PointerButton {
                    pos: tile_rect.center(),
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx_rc.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let tree = [node.clone()];
                    let _ = draw_folder_tile(
                        ui,
                        &FolderCardDrawSpec {
                            node: &node,
                            tree: &tree,
                            sync_status: papercraft_sync::EntitySyncStatus::Synced,
                            tile_w: 240.0,
                            can_add: true,
                            touch_ergonomics: false,
                        },
                        &t,
                        &mut actions,
                    );
                },
            );
            rc_menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        for expected in [
            "Open",
            "New Subfolder...",
            "Edit Folder...",
            "Quick Color",
            "Move to",
            "Library (top level)",
            "Delete Folder...",
        ] {
            assert!(
                rc_menu_texts.iter().any(|(txt, _)| txt == expected),
                "expected right-click menu to contain '{expected}', got {rc_menu_texts:?}"
            );
        }
    }

    #[test]
    fn sidebar_folders_header_removes_plus_button_opens_context_menu_and_tints_default_icon() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(320.0, 600.0);
        let t = Tokens::light();

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, out);
                    }
                }
                _ => {}
            }
        }
        fn has_tinted_mesh(shape: &egui::Shape, target: Color32) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| v.color == target),
                egui::Shape::Vec(items) => items.iter().any(|item| has_tinted_mesh(item, target)),
                _ => false,
            }
        }

        let mut texts = Vec::new();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            texts.clear();
            for clipped in &out.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }

        let folders_hdr = texts
            .iter()
            .find(|(s, _)| s == "Folders")
            .expect("Folders header")
            .1;
        // Sidebar header must not render any `+` button icon near the right edge of the header.
        let right_of_header = Rect::from_min_max(
            pos2(viewport.x - 48.0, folders_hdr.top() - 10.0),
            pos2(viewport.x, folders_hdr.bottom() + 10.0),
        );
        fn has_shape_in(shape: &egui::Shape, region: Rect) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    let b = mesh.calc_bounds();
                    region.intersects(b) && !mesh.vertices.is_empty()
                }
                egui::Shape::Vec(items) => items.iter().any(|i| has_shape_in(i, region)),
                _ => false,
            }
        }
        assert!(
            !shapes
                .iter()
                .any(|c| has_shape_in(&c.shape, right_of_header)),
            "sidebar Folders header must not contain a '+' button on the right"
        );

        // Default uncolored folder row icon in the sidebar uses the active theme accent (not gray).
        assert!(
            shapes.iter().any(|c| has_tinted_mesh(&c.shape, t.accent)),
            "expected default uncolored sidebar folder icon to be tinted with theme accent {:?}",
            t.accent
        );

        // Right-clicking the Folders header opens a context menu with "New Folder..." at top level.
        let rc_pos = folders_hdr.center();
        let mut menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(rc_pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos: rc_pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            menu_texts.clear();
            for clipped in &out.shapes {
                collect_texts(&clipped.shape, &mut menu_texts);
            }
            out.drop_without_applying_deltas();
        }
        let new_folder_pos = menu_texts
            .iter()
            .find(|(s, _)| s == "New Folder...")
            .expect("expected 'New Folder...' in Folders header context menu")
            .1
            .center();
        for (pressed, time) in [(true, 0.20), (false, 0.25)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(new_folder_pos),
                        egui::Event::PointerButton {
                            pos: new_folder_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));
        assert_eq!(app.view.folder_dialog_parent, "");
    }

    #[test]
    fn all_folder_emoji_presets_render_monochrome_in_folder_emoji_font() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.install_rich_fonts_if_needed(ui.ctx());
            let font_id = folder_emoji_font_id(ui.ctx(), 24.0);
            assert_eq!(
                font_id.family,
                egui::FontFamily::Name(crate::FOLDER_EMOJI_FONT_FAMILY.into())
            );
            for &(label, emoji) in FOLDER_EMOJI_PRESETS {
                assert_eq!(
                    papercraft_doc::sanitize_folder_icon(emoji).as_deref(),
                    Some(emoji),
                    "preset '{label}' ({emoji:?}) must pass sanitize_folder_icon"
                );
                let galley =
                    ui.painter()
                        .layout_no_wrap(emoji.to_string(), font_id.clone(), Color32::WHITE);
                let visible: Vec<_> = galley
                    .rows
                    .iter()
                    .flat_map(|row| &row.row.glyphs)
                    .filter(|g| !g.uv_rect.is_nothing())
                    .collect();
                assert!(
                    !visible.is_empty(),
                    "preset '{label}' ({emoji:?}) produced no visible glyph"
                );
                assert!(
                    visible.iter().all(|g| !g.is_color),
                    "preset '{label}' ({emoji:?}) must render monochrome so contrast tint works"
                );
            }
        });
        out.drop_without_applying_deltas();
    }

    #[test]
    fn all_folder_icon_presets_resolve_to_lucide_svgs_and_sanitize() {
        for &(label, token, icon) in FOLDER_ICON_PRESETS {
            assert_eq!(
                folder_lucide_icon(token),
                Some(icon),
                "preset '{label}' must resolve its Lucide icon"
            );
            assert_eq!(
                papercraft_doc::sanitize_folder_icon(token).as_deref(),
                Some(token),
                "preset '{label}' ({token:?}) must pass sanitize_folder_icon"
            );
        }
        for (idx, &(_, emoji)) in FOLDER_EMOJI_PRESETS.iter().enumerate() {
            let (_, token, icon) = FOLDER_ICON_PRESETS[idx];
            assert_eq!(
                folder_icon_for_value(emoji),
                Some(icon),
                "legacy preset '{emoji}' must render as '{token}' automatically"
            );
            assert!(folder_icon_value_matches(Some(emoji), token));
        }
        assert_eq!(folder_lucide_icon("📚"), None);
        assert_eq!(folder_lucide_icon("lucide:unknown"), None);
        assert_eq!(folder_lucide_icon("trophy"), None);
        assert_eq!(folder_icon_for_value("🎉"), None);
        assert!(!folder_icon_value_matches(Some("🎉"), "lucide:trophy"));

        let ctx = egui::Context::default();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for &(_, token, _) in FOLDER_ICON_PRESETS {
                paint_folder_icon(ui, pos2(24.0, 24.0), 18.0, token, Color32::WHITE);
            }
            // Legacy emoji values still fall back to the monochrome emoji font.
            paint_folder_icon(ui, pos2(24.0, 24.0), 18.0, "📚", Color32::WHITE);
        });
        out.drop_without_applying_deltas();
    }

    #[test]
    fn nav_folder_rows_keep_normal_folder_icon_when_custom_emoji_is_set() {
        let mut app = PaperCraftApp::default();
        let color = Color::from_hex("#0D9488").unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Notes" }))
            .unwrap();
        app.session
            .execute(
                "library.folder.setColor",
                &json!({ "path": "Notes", "color": color }),
            )
            .unwrap();
        app.session
            .execute(
                "library.folder.setIcon",
                &json!({ "path": "Notes", "icon": "✏️" }),
            )
            .unwrap();
        assert_eq!(app.session.prefs.folder_icon("Notes"), Some("✏️"));

        let t = Tokens::light();
        let vis = folder_visual_colors(Some(color), &t);
        assert_ne!(vis.icon, t.accent);

        fn has_emoji_glyph(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Text(text) => {
                    let family = egui::FontFamily::Name(crate::FOLDER_EMOJI_FONT_FAMILY.into());
                    text.galley.text() == "✏️"
                        || text
                            .galley
                            .job
                            .sections
                            .iter()
                            .any(|s| s.format.font_id.family == family)
                }
                egui::Shape::Vec(items) => items.iter().any(has_emoji_glyph),
                _ => false,
            }
        }
        fn has_filled_badge(shape: &egui::Shape, fill: Color32) -> bool {
            match shape {
                egui::Shape::Rect(rect) => {
                    rect.fill == fill && rect.corner_radius == CornerRadius::same(4)
                }
                egui::Shape::Vec(items) => items.iter().any(|item| has_filled_badge(item, fill)),
                _ => false,
            }
        }
        fn has_tinted_mesh(shape: &egui::Shape, target: Color32) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| v.color == target),
                egui::Shape::Vec(items) => items.iter().any(|item| has_tinted_mesh(item, target)),
                _ => false,
            }
        }

        for mode in [NavMode::Sidebar, NavMode::Popup] {
            let ctx = egui::Context::default();
            let mut shapes = Vec::new();
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(320.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        app.install_rich_fonts_if_needed(ui.ctx());
                        crate::theme::apply_light_visuals(ui.ctx());
                        draw_library_nav(&mut app, ui, &t, mode);
                    },
                );
                shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
            }

            assert!(
                !shapes.iter().any(|c| has_emoji_glyph(&c.shape)),
                "nav folder row in {mode:?} must not replace the folder icon with a custom emoji"
            );
            assert!(
                !shapes.iter().any(|c| has_filled_badge(&c.shape, vis.icon)),
                "nav folder row in {mode:?} must not draw a filled rounded-square icon badge"
            );
            assert!(
                shapes.iter().any(|c| has_tinted_mesh(&c.shape, vis.icon)),
                "nav folder row in {mode:?} must keep the normal folder icon tinted with {:?}",
                vis.icon
            );
        }
    }

    #[test]
    fn folder_context_menu_moves_folder_and_preserves_color_icon_and_scope() {
        let mut app = PaperCraftApp::default();
        let teal = Color::from_hex("#0D9488").unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "School" }))
            .unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math/Algebra" }))
            .unwrap();
        app.session
            .execute(
                "library.folder.setColor",
                &json!({ "path": "Math", "color": teal }),
            )
            .unwrap();
        app.session
            .execute(
                "library.folder.setIcon",
                &json!({ "path": "Math", "icon": "📚" }),
            )
            .unwrap();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Linear", "folder_path": "Math/Algebra" }),
            )
            .unwrap();
        set_scope(&mut app, LibraryScope::Folder("Math".to_string()));
        // Collapse Math so we verify hidden subfolders still stay excluded as move targets.
        app.view.library_collapsed_folders.push("Math".to_string());

        let ctx = egui::Context::default();
        let viewport = Vec2::new(320.0, 680.0);
        let t = Tokens::light();

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, out);
                    }
                }
                _ => {}
            }
        }

        let mut math_pos = None;
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                collect_texts(&clipped.shape, &mut texts);
            }
            math_pos = texts
                .into_iter()
                .find(|(txt, _)| txt == "Math")
                .map(|(_, r)| r.center());
            out.drop_without_applying_deltas();
        }
        let pos = math_pos.expect("expected 'Math' folder row in sidebar");

        // Open right-click context menu on "Math".
        let mut popup_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            popup_texts.clear();
            for clipped in &out.shapes {
                collect_texts(&clipped.shape, &mut popup_texts);
            }
            out.drop_without_applying_deltas();
        }

        assert!(popup_texts.iter().any(|(txt, _)| txt == "Edit Folder..."));
        assert!(
            !popup_texts
                .iter()
                .any(|(txt, _)| txt == "Rename or Move...")
        );
        assert!(popup_texts.iter().any(|(txt, _)| txt == "Move to"));
        assert!(
            popup_texts
                .iter()
                .any(|(txt, _)| txt == "Library (top level)")
        );
        assert!(
            !popup_texts.iter().any(|(txt, _)| txt == "Algebra"),
            "descendant folders must not appear as Move to destinations"
        );

        // Pick the "School" row inside the Move to menu (below the "Move to" label).
        let move_header_y = popup_texts
            .iter()
            .find(|(txt, _)| txt == "Move to")
            .expect("Move to header")
            .1
            .bottom();
        let target_pos = popup_texts
            .iter()
            .find(|(txt, r)| txt == "School" && r.top() > move_header_y)
            .expect("School destination in Move to menu")
            .1
            .center();
        for (pressed, time) in [(true, 0.20), (false, 0.25)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(target_pos),
                        egui::Event::PointerButton {
                            pos: target_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    draw_library_nav(&mut app, ui, &t, NavMode::Sidebar);
                },
            );
            out.drop_without_applying_deltas();
        }

        let known = known_library_folders(&app);
        assert!(known.iter().any(|p| p == "School/Math"));
        assert!(known.iter().any(|p| p == "School/Math/Algebra"));
        assert!(!known.iter().any(|p| p == "Math"));
        assert_eq!(app.session.prefs.folder_color("School/Math"), Some(teal));
        assert_eq!(app.session.prefs.folder_icon("School/Math"), Some("📚"));
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|nb| nb.title == "Linear" && nb.folder_path == "School/Math/Algebra")
        );

        // Moving back to top level via direct action works and restores the open scope.
        apply_library_action(
            &mut app,
            LibraryAction::MoveFolder {
                old_path: "School/Math".to_string(),
                new_path: "Math".to_string(),
            },
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Math".to_string())
        );
        assert_eq!(app.session.prefs.folder_color("Math"), Some(teal));
        assert_eq!(app.session.prefs.folder_icon("Math"), Some("📚"));
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|nb| nb.title == "Linear" && nb.folder_path == "Math/Algebra")
        );
    }

    #[test]
    fn validate_folder_relocation_rejects_cycles_duplicates_and_excess_depth() {
        let mut existing = vec![
            "A".to_string(),
            "A/B".to_string(),
            "C".to_string(),
            "A/dup".to_string(),
            "C/dup".to_string(),
        ];
        // Build a chain at depth `MAX_FOLDER_DEPTH - 1`, so moving `A` (which has child `B`)
        // under it would place `B` at depth `MAX_FOLDER_DEPTH + 1`.
        let mut deep_parent = "C".to_string();
        for level in 2..MAX_FOLDER_DEPTH {
            deep_parent = format!("{deep_parent}/L{level}");
            existing.push(deep_parent.clone());
        }
        assert!(validate_folder_relocation("A", "A", "A/B", &existing).is_err());
        assert!(validate_folder_relocation("A/dup", "dup", "C", &existing).is_err());
        assert!(validate_folder_relocation("A", "A", &deep_parent, &existing).is_err());
        assert_eq!(
            validate_folder_relocation("A", "A", "C", &existing).unwrap(),
            "C/A"
        );
    }

    #[test]
    fn mobile_library_drawer_places_soft_theme_scrollbar_in_outer_gutter() {
        let mut app = PaperCraftApp::default();
        app.view.touch_ergonomics_active = true;
        app.view.library_sidebar_drawer_open = true;
        app.session.prefs.theme = papercraft_doc::UiTheme::Light;
        app.session.prefs.infinite_theme = papercraft_doc::InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(papercraft_color::Color::from_hex("#B81A6B").unwrap()),
            tint_intensity: 85.0,
            ..papercraft_doc::InfiniteThemeConfig::default()
        };
        for idx in 0..24 {
            app.session
                .prefs
                .library_folders
                .push(format!("Folder {idx:02}"));
        }

        let t = Tokens::for_prefs(&app.session.prefs);
        let ctx = egui::Context::default();
        let avail = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(390.0, 620.0));
        let mut drawer_rect = None;
        let mut last_shapes = Vec::new();
        for i in 0..16 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(avail),
                    time: Some(f64::from(i) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    drawer_rect = show_sidebar_overlay(&mut app, ui, avail, &t);
                },
            );
            last_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let drawer = drawer_rect.expect("mobile library overlay drawer rect");
        let expected_fill = t.scrollbar_thumb_rest().gamma_multiply(0.30);
        let thumb = last_shapes
            .iter()
            .find_map(|cs| {
                if let egui::Shape::Rect(r) = &cs.shape
                    && r.fill == expected_fill
                    && r.rect.height() >= 30.0
                    && r.rect.width() <= 10.0
                {
                    Some(r.rect)
                } else {
                    None
                }
            })
            .expect("expected soft theme-tinted scrollbar thumb in Library drawer gutter");

        let content_right = drawer.right() - f32::from(SIDEBAR_FRAME_MARGIN.right);
        assert!(
            thumb.left() >= content_right && thumb.right() <= drawer.right(),
            "Library drawer scrollbar {thumb:?} must sit inside right gutter [{content_right}, {}]",
            drawer.right()
        );
    }

    #[test]
    fn breadcrumb_layout_adapts_from_desktop_full_path_to_mobile_compact_collapse() {
        let mut app = PaperCraftApp::default();
        for folder in [
            "University/2026/Semester 1/Engineering/Math/Calculus",
            "University/2026/Semester 1/Engineering/Math/Algebra",
            "University/2026/Semester 1/Engineering/Physics",
        ] {
            app.session
                .execute("library.folder.create", &json!({ "path": folder }))
                .unwrap();
        }
        let tree = folder_tree(&app);
        let scope = LibraryScope::Folder(
            "University/2026/Semester 1/Engineering/Math/Calculus".to_string(),
        );
        let entries = build_breadcrumb_entries(&scope, &tree);
        assert_eq!(entries.len(), 7);
        assert!(entries[5].has_siblings, "Math has sibling Physics");
        assert!(entries[6].has_siblings, "Calculus has sibling Algebra");

        let widths = [42.0_f32, 62.0, 32.0, 68.0, 74.0, 34.0, 54.0];
        let desk = BreadcrumbMetrics::for_touch(false);
        let touch = BreadcrumbMetrics::for_touch(true);

        // Wide desktop keeps the complete hierarchy untruncated.
        let wide = plan_breadcrumb_layout(&entries, &widths, 900.0, desk, false);
        assert!(wide.hidden.is_empty());
        assert_eq!(wide.leading.len(), 7);
        assert!(wide.leading.iter().all(|s| !s.truncated));

        // Medium width keeps Library + overflow + trailing ancestors.
        let medium = plan_breadcrumb_layout(&entries, &widths, 360.0, desk, false);
        assert_eq!(medium.leading.len(), 1);
        assert_eq!(medium.leading[0].entry_index, 0);
        assert!(!medium.hidden.is_empty());
        assert_eq!(medium.hidden[0], 1);
        assert_eq!(medium.trailing.last().unwrap().entry_index, 6);

        // Narrow mobile folds Library into `…` so parent + current remain readable.
        let long_widths = [44.0_f32, 96.0, 60.0, 96.0, 120.0, 130.0, 148.0];
        let mobile = plan_breadcrumb_layout(&entries, &long_widths, 310.0, touch, true);
        assert!(mobile.leading.is_empty());
        assert_eq!(mobile.hidden, vec![0, 1, 2, 3, 4]);
        assert_eq!(
            mobile
                .trailing
                .iter()
                .map(|s| s.entry_index)
                .collect::<Vec<_>>(),
            vec![5, 6]
        );

        // Ultra-narrow falls back to `… > Current` without panicking.
        let tiny = plan_breadcrumb_layout(&entries, &long_widths, 140.0, touch, true);
        assert!(tiny.leading.is_empty());
        assert_eq!(tiny.hidden, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(tiny.trailing.len(), 1);
        assert_eq!(tiny.trailing[0].entry_index, 6);

        // Hostile widths (NaN, Infinity, negative, zero) always produce a valid plan.
        for bad_w in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -50.0, 0.0] {
            let safe = plan_breadcrumb_layout(&entries, &long_widths, bad_w, desk, false);
            let visible_count = safe.leading.len() + safe.trailing.len();
            assert!(
                visible_count >= 1,
                "expected visible crumb for width {bad_w}"
            );
        }
    }

    #[test]
    fn breadcrumb_up_button_sibling_switcher_and_overflow_menu_navigate_end_to_end() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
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

        fn click_breadcrumb(
            ctx: &egui::Context,
            scope: &LibraryScope,
            tree: &[FolderNode],
            viewport: Vec2,
            touch: bool,
            pos: egui::Pos2,
            t0: f64,
        ) -> (Vec<LibraryAction>, Vec<(String, Rect)>) {
            let t = Tokens::light();
            let mut actions = Vec::new();
            let mut texts = Vec::new();
            for (step, pressed) in [(0.0, true), (0.04, false), (0.08, false)] {
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if step < 0.06 {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                        time: Some(t0 + step),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        egui::CentralPanel::default().show(ui, |ui| {
                            draw_scope_breadcrumb(
                                ui,
                                BreadcrumbContext {
                                    scope,
                                    tree,
                                    touch_ergonomics: touch,
                                    popup_max_width: 236.0,
                                },
                                &t,
                                &mut actions,
                            );
                        });
                    },
                );
                texts = collect_texts(&out.shapes);
                out.drop_without_applying_deltas();
            }
            (actions, texts)
        }

        let mut app = PaperCraftApp::default();
        for folder in ["Math/Algebra", "Math/Calculus", "Math/Geometry", "Physics"] {
            app.session
                .execute("library.folder.create", &json!({ "path": folder }))
                .unwrap();
        }
        let tree = folder_tree(&app);
        let scope = LibraryScope::Folder("Math/Calculus".to_string());
        let ctx = egui::Context::default();
        let desktop = Vec2::new(680.0, 380.0);
        let t = Tokens::light();

        // Prime initial desktop frame and verify all crumbs fit on one row.
        let mut up_center = egui::Pos2::ZERO;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, desktop)),
                time: Some(0.01),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    let origin = ui.cursor().min;
                    up_center = pos2(origin.x + 12.0, origin.y + 12.0);
                    let mut actions = Vec::new();
                    draw_scope_breadcrumb(
                        ui,
                        BreadcrumbContext {
                            scope: &scope,
                            tree: &tree,
                            touch_ergonomics: false,
                            popup_max_width: 236.0,
                        },
                        &t,
                        &mut actions,
                    );
                });
            },
        );
        let initial_texts = collect_texts(&out.shapes);
        out.drop_without_applying_deltas();

        let lib_r = initial_texts
            .iter()
            .find(|(s, _)| s == "Library")
            .expect("Library crumb")
            .1;
        let math_r = initial_texts
            .iter()
            .find(|(s, _)| s == "Math")
            .expect("Math crumb")
            .1;
        let calc_r = initial_texts
            .iter()
            .find(|(s, _)| s == "Calculus")
            .expect("Calculus crumb")
            .1;
        assert!((lib_r.center().y - calc_r.center().y).abs() <= 2.0);
        assert!(lib_r.right() < math_r.left());
        assert!(math_r.right() < calc_r.left());

        // 1. Clicking `[<]` up button jumps straight to immediate parent (`Math`).
        let (up_actions, _) =
            click_breadcrumb(&ctx, &scope, &tree, desktop, false, up_center, 0.20);
        assert_eq!(
            up_actions,
            vec![LibraryAction::Navigate(LibraryScope::Folder(
                "Math".to_string()
            ))]
        );

        // 2. Clicking current folder (`Calculus ⌄`) opens sibling menu; clicking `Algebra` navigates directly.
        let (_, popup_texts) =
            click_breadcrumb(&ctx, &scope, &tree, desktop, false, calc_r.center(), 0.50);
        assert!(
            popup_texts.iter().any(|(s, _)| s == "In Math"),
            "expected sibling popup header 'In Math', got {popup_texts:?}"
        );
        let algebra_pos = popup_texts
            .iter()
            .find(|(s, _)| s == "Algebra")
            .expect("Algebra sibling entry")
            .1
            .center();
        let (sib_actions, _) =
            click_breadcrumb(&ctx, &scope, &tree, desktop, false, algebra_pos, 0.80);
        assert_eq!(
            sib_actions,
            vec![LibraryAction::Navigate(LibraryScope::Folder(
                "Math/Algebra".to_string()
            ))]
        );

        // 3. Desktop separator between `Library` and `Math` switches `Math`'s siblings (`Physics`).
        let sep_pos = pos2((lib_r.right() + math_r.left()) * 0.5, math_r.center().y);
        let (_, anc_popup_texts) =
            click_breadcrumb(&ctx, &scope, &tree, desktop, false, sep_pos, 1.10);
        assert!(
            anc_popup_texts.iter().any(|(s, _)| s == "In Library"),
            "expected top-level sibling popup 'In Library', got {anc_popup_texts:?}"
        );
        let physics_pos = anc_popup_texts
            .iter()
            .find(|(s, _)| s == "Physics")
            .expect("Physics top-level sibling")
            .1
            .center();
        let (anc_sib_actions, _) =
            click_breadcrumb(&ctx, &scope, &tree, desktop, false, physics_pos, 1.40);
        assert_eq!(
            anc_sib_actions,
            vec![LibraryAction::Navigate(LibraryScope::Folder(
                "Physics".to_string()
            ))]
        );

        // 4. Touch mode keeps separators passive so mobile taps never misfire on chevrons.
        let entries = build_breadcrumb_entries(&scope, &tree);
        assert!(separator_is_interactive(&entries, 1, false));
        assert!(!separator_is_interactive(&entries, 1, true));
        assert!(!separator_is_interactive(&entries, 2, false));

        // 5. Mobile deep path collapses leading ancestors into `…` and opens Parent levels menu.
        let mut mobile_app = PaperCraftApp::default();
        for folder in [
            "University/2026/Semester 1/Differential Equations/Applied Multivariable Calculus",
            "University/2026/Semester 1/Differential Equations/Applied Linear Algebra",
        ] {
            mobile_app
                .session
                .execute("library.folder.create", &json!({ "path": folder }))
                .unwrap();
        }
        let mobile_tree = folder_tree(&mobile_app);
        let mobile_scope = LibraryScope::Folder(
            "University/2026/Semester 1/Differential Equations/Applied Multivariable Calculus"
                .to_string(),
        );
        let mobile_ctx = egui::Context::default();
        let mobile_vp = Vec2::new(340.0, 420.0);
        let mut ellipsis_center = egui::Pos2::ZERO;
        let out = mobile_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, mobile_vp)),
                time: Some(0.01),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    let origin = ui.cursor().min;
                    let m_touch = BreadcrumbMetrics::for_touch(true);
                    ellipsis_center = pos2(
                        origin.x
                            + m_touch.up_btn_w
                            + m_touch.up_gap
                            + m_touch.item_gap * 2.0
                            + m_touch.ellipsis_w * 0.5,
                        origin.y + m_touch.row_h * 0.5,
                    );
                    let mut actions = Vec::new();
                    draw_scope_breadcrumb(
                        ui,
                        BreadcrumbContext {
                            scope: &mobile_scope,
                            tree: &mobile_tree,
                            touch_ergonomics: true,
                            popup_max_width: 236.0,
                        },
                        &t,
                        &mut actions,
                    );
                });
            },
        );
        let mobile_texts = collect_texts(&out.shapes);
        out.drop_without_applying_deltas();
        assert!(
            mobile_texts
                .iter()
                .all(|(_, r)| r.right() <= mobile_vp.x + 1.0),
            "mobile breadcrumb must never overflow viewport: {mobile_texts:?}"
        );
        let (_, hidden_menu_texts) = click_breadcrumb(
            &mobile_ctx,
            &mobile_scope,
            &mobile_tree,
            mobile_vp,
            true,
            ellipsis_center,
            0.20,
        );
        assert!(
            hidden_menu_texts.iter().any(|(s, _)| s == "Parent levels"),
            "expected 'Parent levels' menu header, got {hidden_menu_texts:?}"
        );
        let uni_pos = hidden_menu_texts
            .iter()
            .find(|(s, _)| s == "University")
            .expect("University entry inside hidden ancestors popup")
            .1
            .center();
        let (jump_actions, _) = click_breadcrumb(
            &mobile_ctx,
            &mobile_scope,
            &mobile_tree,
            mobile_vp,
            true,
            uni_pos,
            0.50,
        );
        assert_eq!(
            jump_actions,
            vec![LibraryAction::Navigate(LibraryScope::Folder(
                "University".to_string()
            ))]
        );
    }
}

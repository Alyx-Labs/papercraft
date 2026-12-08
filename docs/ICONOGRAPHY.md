# Iconography

PaperCraft uses a single outline icon set: [Lucide](https://lucide.dev/), vendored from the official `icons/` directory at release `1.72.0`.

Only the SVG files used by the app and the upstream ISC license are stored in `crates/ui-egui/assets/icons/lucide/`. The app embeds these assets at compile time and renders them through `egui_extras` as theme-tinted textures. Their 24×24 view box, 2 px outline, and rounded line caps and joins keep the controls visually consistent in light and dark themes.

## Adding or changing an icon

1. Add the official SVG from the pinned release to the local asset folder. Do not copy the full icon collection into the app.
2. Keep `currentColor`, the 24×24 view box, the outline weight, and rounded line caps and joins. The shared renderer applies the current UI color.
3. Add a semantic `Icon` variant or update its mapping in `crates/ui-egui/src/icons.rs`; UI code should use that registry instead of loading or drawing an icon itself.
4. Update this document if an asset needs a local adjustment or if the pinned Lucide release changes. Keep the upstream ISC license with the SVG assets.

All upstream Lucide `1.72.0` SVG files are unmodified upstream assets. Local bespoke icons built to match Lucide's `24×24` view box, `2 px` stroke weight, `currentColor`, and rounded caps/joins (`page-lock.svg`, `page-lock-open.svg`) are listed below.

The `mouse-pointer-2.svg` asset supplies the Select arrow in the canvas toolbar.
The `image.svg` asset supplies the Insert Image action button (`Icon::Image`) in the canvas toolbar.
The `link.svg` asset supplies the Insert / Edit Link action (`Icon::Link`) in the floating text editing dock.
The `folder.svg`, `folder-plus.svg`, `folder-input.svg`, `star.svg`, `tag.svg`, `list.svg`, `layout-grid.svg`, `arrow-up-down.svg`, `arrow-up.svg`, `arrow-down.svg`, `bookmark.svg`, `rotate-cw.svg`, `square-check.svg`, and `arrow-right-left.svg` assets supply Library organization (folders, favorites, tags, sorting, grid/list layout) and Page management (bookmarks, reordering, rotation, batch multi-select, page transfer/merge) controls.
The `folder-open.svg`, `folder-pen.svg`, `inbox.svg`, `chevron-down.svg`, and `ellipsis.svg` assets (together with the existing `chevron-right.svg`) supply the Library sidebar folder tree: the open folder, Rename Folder, Unfiled notebooks, expand/collapse toggles, and per-folder action menus.

Additional Lucide `1.72.0` outline assets for writing tools, shape styling, selection, rich text formatting, and stickers:

- `pencil-line.svg` (`Icon::Pencil`) — graphite Pencil writing tool
- `lasso.svg` (`Icon::Lasso`) — freeform lasso selection mode
- `pentagon.svg` (`Icon::PolygonShape`) — freeform/recognized polygon shape
- `paint-bucket.svg` (`Icon::FillBucket`) — shape fill color and opacity toggle
- `clipboard-paste.svg` (`Icon::Paste`) — paste selection across pages and notebooks
- `letter-b.svg` (`Icon::Bold`) — bold rich text span toggle
- `italic.svg` (`Icon::Italic`) — italic rich text span toggle
- `underline.svg` (`Icon::Underline`) — underline rich text span toggle
- `text-align-start.svg` (`Icon::AlignLeft`) — left-aligned text paragraph
- `text-align-center.svg` (`Icon::AlignCenter`) — center-aligned text paragraph
- `text-align-end.svg` (`Icon::AlignRight`) — right-aligned text paragraph
- `list-todo.svg` (`Icon::CheckList`) — interactive checkbox list toggle
- `sticker.svg` (`Icon::Sticker`) — saved stickers & reusable elements library
- `laser.svg` (`Icon::LaserPointer`) — ephemeral presentation laser pointer tool
- `chevron-up.svg` (`Icon::ChevronUp`) — expand/collapse toggle for the Pages sidebar active-page footer card
- `grip-horizontal.svg` (`Icon::GripHorizontal`) — top drag-handle grip on the floating color dock
- `type.svg` (`Icon::Text`) — Text Box insertion tool in the primary canvas toolbar
- `house.svg` (`Icon::Home`) — Home tab at the left edge of the open-notebook tab strip
- `globe.svg` (`Icon::Globe`) — discreet website link icon (`papercraft.ink`) in the Home library sidebar footer
- `circle-question-mark.svg` (`Icon::Help`) — minimalist bottom-right keyboard shortcuts modal trigger button
- `keyboard.svg` (`Icon::Keyboard`) — Keyboard Shortcuts modal header icon
- `refresh-cw.svg` / `refresh-cw-off.svg` (`Icon::Sync` / `Icon::SyncOff`) — server sync controls and icon-only notebook card sync state indicators (slashed gray icon when local-only sync is off)
- `lock.svg` (`Icon::Lock`) — privacy and server access closed-lock indicator
- `lock-open.svg` (`Icon::LockOpen`) — server access open-lock indicator
- `page-lock.svg` (`Icon::PageLock`) — Read-Only mode locked page indicator in the editor toolbar (custom Lucide-style sheet with closed padlock)
- `page-lock-open.svg` (`Icon::PageLockOpen`) — Read-Only mode unlocked page indicator in the editor toolbar (custom Lucide-style sheet with open padlock)
- `scissors.svg` (`Icon::Cut`) — cut selected objects in the floating selection popup (shared with `Icon::StrokeEraser`)
- `group.svg` / `ungroup.svg` (`Icon::Group` / `Icon::Ungroup`) — persistent object grouping controls in the floating selection popup
- `download.svg` (`Icon::Download`) — export confirmation action and portable sticker pack import
- `package.svg` (`Icon::Package`) — Complete Backup format card in the Export Notebook modal
- `panel-top.svg` (`Icon::PanelTop`) — Top toolbar docking option in Appearance settings
- `panel-bottom.svg` (`Icon::PanelBottom`) — Bottom toolbar docking option in Appearance settings
- `panel-left.svg` (`Icon::PanelLeft`) — Left toolbar docking option in Appearance settings
- `panel-right.svg` (`Icon::PanelRight`) — Right toolbar docking option in Appearance settings
- `printer.svg` (`Icon::Print`) — direct print action in toolbar, menus, shortcuts, and Print Notebook modal
- `minus.svg` (`Icon::Minus`) — clean zoom-out button icon in the bottom canvas HUD (shared with `Icon::LineShape`)



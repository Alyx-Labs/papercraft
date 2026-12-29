# Iconography

PaperCraft uses four complementary local SVG asset sets, all embedded at compile time through the semantic `Icon` registry in `crates/ui-egui/src/icons.rs`:

1. **Lucide Outline UI Icons (`crates/ui-egui/assets/icons/lucide/`)**: Vendored from the official `icons/` directory at release `1.72.0` (with ISC license preserved). Their `24×24` view box, harmonized `1.35 px` outline (thinned to `1.15 px` for top-toolbar utility icons via `IconAssetVariant::LucideThin`), `currentColor`, and rounded caps/joins keep chrome, navigation, and settings controls visually consistent across light and dark themes.
2. **Custom Tool Line-Art & Active Color SVGs (`crates/ui-egui/assets/icons/tools/` and `outline/`)**: Bespoke `24×24` vector pairs (`1.35 px` stroke weight, symmetric 45° geometry, rounded caps/joins) for the 17 primary canvas tools (`select.svg`, `lasso.svg`, `fountain-pen.svg`, `ball-pen.svg`, `brush-pen.svg`, `pencil.svg`, `highlighter.svg`, `eraser.svg`, `laser-pointer.svg`, `text.svg`, `shapes.svg`, `sticky-note.svg`, `insert-space.svg`, `ruler.svg`, `image.svg`, `sticker.svg`, `equation.svg`). Inactive tools render from `outline/*.svg` as crisp `currentColor` line-art; when clicked/selected, they switch to their matching two-tone colored SVGs while preserving identical geometry and adapting `currentColor` external linework to light or dark surfaces.
3. **Custom Navigation SVGs (`crates/ui-egui/assets/icons/navigation/`)**: Bespoke navigation artwork used only at its designated UI location. The Library sidebar's `folder-closed.svg` and `folder-open.svg` pair uses its original `24×20` aspect ratio, translucent `currentColor` fills for light folder-specific tints, and solid `currentColor` outlines that follow each folder's assigned color. The Library grid's `folder-card.svg` (`Icon::FolderCard`) preserves its original `360×310` translucent glass folder geometry and layered gradients without drop-shadow or blur filters, recoloring dynamically to each folder's assigned color without mutating the source asset.
4. **Community Link SVGs (`crates/ui-egui/assets/icons/social/`)**: A single `24×24` `currentColor` brand glyph (`community.svg`, `Icon::Community`) used only as the clickable community link in the Home library sidebar footer. Its geometry is derived from Simple Icons (CC0-1.0); the underlying brand remains the property of its owner and is used solely to point at PaperCraft's official community server.

Folder customization offers 39 Lucide presets (`FOLDER_ICON_PRESETS` in `crates/ui-egui/src/library_folders.rs`), each mapped to a dedicated semantic `Icon::Folder*` variant using the same vendored `lucide-static 1.72.0` files and `1.35 px` stroke. Values are stored additively as `lucide:<svg-name>`. Legacy emoji values from older clients map by index to the equivalent Lucide preset and therefore display the new icon automatically, without rewriting saved data or changing the schema; emoji strings outside the old preset list still render through the monochrome Noto Emoji font.

## Adding or changing an icon

1. For UI/chrome icons, add the official SVG from the pinned Lucide release to `crates/ui-egui/assets/icons/lucide/` (keep `currentColor`, `24×24` view box, `1.35 px` stroke weight to match the rest of the set, and rounded caps/joins). For primary canvas tool icons, provide matching `24×24` (`1.35 px` stroke) line-art pairs in `crates/ui-egui/assets/icons/tools/outline/` (`fill="none"`, `stroke="currentColor"`) and `crates/ui-egui/assets/icons/tools/` (active two-tone colored fills). Location-specific bespoke navigation artwork belongs in `crates/ui-egui/assets/icons/navigation/` and must retain its intended aspect ratio and theme-safe `currentColor` styling. Community-link brand glyphs belong in `crates/ui-egui/assets/icons/social/` with a `24×24` viewBox and theme-tintable `currentColor` fill.
2. Add or update the semantic `Icon` variant, `Icon::is_multicolor`, `icon_svg`, and `icon_outline_svg` mappings in `crates/ui-egui/src/icons.rs`; UI code should use that registry instead of loading or drawing an icon itself.
3. Update this document if an asset needs a local adjustment or if the pinned Lucide release changes. Keep the upstream ISC license with the Lucide SVG assets.

All vendored Lucide `1.72.0` SVG files use a unified `1.35 px` stroke weight (preserving the original geometry, ISC license, and `24×24` viewBox) to match PaperCraft's linework weight. Local chrome icons (`file-pdf.svg`, `page-lock.svg`, `page-lock-open.svg`, `shield-key.svg`, and the filled `currentColor` drafting-compass icon `blueprint.svg`) and custom tool SVG pairs (`crates/ui-egui/assets/icons/tools/*.svg` & `outline/*.svg`) are listed below.

## Rendering & Crispness

- **1:1 Physical-Pixel Rasterization**: Both `crates/ui-egui/src/icons.rs` and `apps/papercraft-server/src/icons.rs` rasterize SVGs on demand to exact physical screen pixel dimensions (`rect.size() * effective_pixels_per_point`, clamped cleanly to `1..=512 px`), eliminating mipmap-less GPU minification dropouts and HiDPI/zoom magnification blur. The Home header brand badge (`crates/ui-egui/src/home.rs`) likewise pre-scales down to exact physical pixels via premultiplied-alpha `Lanczos3` filtering (`1..=128 px`) with RGB clamping against alpha to prevent halos.
- **Physical-Pixel Grid Snapping**: Before painting, `snap_icon_rect_to_pixels` snaps the destination quad origin and uniform physical size onto integer physical pixel boundaries (`pixels_per_point = native_pixels_per_point * zoom_factor`), avoiding subpixel bilinear blurring on odd-sized icons centered inside even controls or fractional desktop scales (`125%`, `150%`, `175%`, custom UI zoom).
- **Bounded Scale-Aware Texture Cache**: Icon textures are keyed by `(icon, variant, size_px)` inside a bounded in-context LRU cache (`MAX_ICON_CACHE_ENTRIES = 256`, `MAX_ICON_CACHE_BYTES = 8 MiB` in the editor; `96` / `4 MiB` in `papercraft-server`), capping dynamic tool color variants (`DYNAMIC_ICON_CACHE_CAPACITY = 8`) and automatically evicting obsolete DPI/zoom textures and excess resize intermediates after a short 2-pass grace window so changing monitors, OS scaling, or UI zoom never leaks VRAM/RAM.

## Custom Canvas Tool SVGs (`crates/ui-egui/assets/icons/tools/` & `outline/`)

- `select.svg` (`Icon::Select`) — dashed marquee box with two-tone sky-blue cursor arrow when selected
- `lasso.svg` (`Icon::Lasso`) — organic dashed freeform lasso loop with highlighted knot circle
- `fountain-pen.svg` (`Icon::FountainPen`) — diagonal fountain pen nib with gold split-tone tip, cobalt barrel, and ink stroke when selected
- `ball-pen.svg` (`Icon::BallPen`) — diagonal retractable ballpoint pen with sky-blue barrel, silver cone, and ink stroke when selected
- `brush-pen.svg` (`Icon::BrushPen`) — tapered brush pen with violet ferrule/tip, warm collar, and ink stroke when selected
- `pencil.svg` (`Icon::Pencil`) — fluted wood pencil with coral-red barrel, cream cone, and graphite stroke when selected
- `highlighter.svg` (`Icon::Highlighter`) — chisel-tip highlighter marker with translucent neon-yellow swipe when selected
- `eraser.svg` (`Icon::Eraser`) — angled two-tone pastel-pink and white eraser block with sky-blue band and baseline
- `laser-pointer.svg` (`Icon::LaserPointer`) — diagonal metallic pointer wand with glowing crimson laser burst when selected
- `text.svg` (`Icon::Text`) — sky-tinted text box frame with side resize handles and centered serif `T`
- `shapes.svg` (`Icon::ShapeTool`) — color-coded triangle, circle, and rounded square with smart-shape connector nodes
- `sticky-note.svg` (`Icon::StickyNote`) — warm sunshine-yellow note card with folded bottom-right corner and two writing lines
- `insert-space.svg` (`Icon::InsertSpace`) — tinted horizontal blank band between page split lines with crisp vertical up/down expand arrows
- `ruler.svg` (`Icon::Ruler`) — diagonal graduated straightedge ruler with warm amber two-tone fill when selected
- `image.svg` (`Icon::Image`) — framed sky, amber sun, and emerald mountain landscape card
- `sticker.svg` (`Icon::Sticker`) — circular smiling yellow sticker with rosy cheeks and curled peel corner
- `equation.svg` (`Icon::Equation`) — soft indigo framed card with crisp serif summation symbol (`Σ`)

## Lucide `1.72.0` & Chrome SVG Notes (`crates/ui-egui/assets/icons/lucide/`)

The `link.svg` asset supplies the Insert / Edit Link action (`Icon::Link`) in the floating text editing dock.
The `folder.svg`, `folder-plus.svg`, `folder-input.svg`, `star.svg`, `tag.svg`, `list.svg`, `layout-grid.svg`, `arrow-up-down.svg`, `arrow-up.svg`, `arrow-down.svg`, `bookmark.svg`, `rotate-cw.svg`, `square-check.svg`, and `arrow-right-left.svg` assets supply Library organization (folders, favorites, tags, sorting, grid/list layout) and Page management (bookmarks, reordering, rotation, batch multi-select, page transfer/merge) controls.
The Lucide `folder-open.svg`, `folder-pen.svg`, `inbox.svg`, `chevron-down.svg`, and `ellipsis.svg` assets (together with the existing `chevron-right.svg`) supply Library folder actions and navigation outside the docked sidebar's custom folder rows and the Library grid's translucent folder cards: the compact Browse popup's open folder, Rename Folder, Unfiled notebooks, expand/collapse toggles, and per-folder action menus. The docked sidebar itself switches between `navigation/folder-closed.svg` (`Icon::FolderSidebar`) and `navigation/folder-open.svg` (`Icon::FolderSidebarOpen`) when its folder is selected, and the open-folder title header uses that same open asset. Library grid folder cards render `navigation/folder-card.svg` (`Icon::FolderCard`, `360×310` aspect ratio) with dynamic color tinting for custom folder colors. Folder list rows, menus, pickers, empty states, and other screens keep their existing icons.

Additional Lucide `1.72.0` outline assets for secondary tool modes, shape styling, rich text formatting, and workspace chrome:

- `signature.svg` / `ruler.svg` (`Icon::HighlighterFreehand` / `Icon::HighlighterStraight`) — freehand vs straight highlighter sub-mode toggle
- `scissors.svg` / `crosshair.svg` (`Icon::StrokeEraser` / `Icon::PrecisionEraser`) — stroke vs pixel eraser sub-mode toggle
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
- `chevron-up.svg` (`Icon::ChevronUp`) — Add Page quick menu toggle in the Pages sidebar footer and bottom toolbar indicators
- `file-pdf.svg` (`Icon::PdfFile`) — Insert PDF action in the Pages sidebar footer and Add Page quick menu
- `grip-horizontal.svg` (`Icon::GripHorizontal`) — top drag-handle grip on the floating color dock
- `grip-vertical.svg` (`Icon::GripVertical`) — right-side drag-handle grip for reordering rows in the Customize Toolbar modal
- `house.svg` (`Icon::Home`) — Home tab at the left edge of the open-notebook tab strip
- `globe.svg` (`Icon::Globe`) — discreet website link icon (`papercraft.ink`) in the Home library sidebar footer
- `social/community.svg` (`Icon::Community`) — discreet community link icon beside the website link in the Home library sidebar footer; opens the official PaperCraft community invite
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
- `shapes.svg` (`Icon::QuickShapes`) — **Shapes** tab icon in the Customize Toolbar modal for enabling individual geometric shape buttons on the toolbar (all off by default)
- `maximize-2.svg` / `minimize-2.svg` (`Icon::Fullscreen` / `Icon::ExitFullscreen`) — enter and exit cross-platform fullscreen toggle in the editor toolbar
- `blueprint.svg` (`Icon::Blueprint`) — drafting compass icon (filled `currentColor` artwork tinted with PaperCraft's signature blue) for toggling Blueprint drafting mode in the Pages sidebar header and indicating pages with annotations outside page boundaries

## Notebook Cover SVGs (`crates/compose/assets/covers/`)

PaperCraft embeds 18 shell-free `1536×1960` vector notebook cover artworks grouped into three illustrated categories (`Artistic & Editorial`, `Technical & Precision`, `Textured & Pattern`), paired with 6 dynamically shaded `Classic Hardcovers` and arbitrary `Custom` RGB covers rendered from the same satin-gradient spine template (`crates/compose/src/cover.rs`, wrapped for UI book thumbnails by `crates/ui-egui/src/cover_art.rs`):

- **Artistic & Editorial**: `risograph-arch.svg`, `soft-dusk.svg`, `brutalist-monolith.svg`, `sunburst-waves.svg`, `bauhaus-balance.svg`, `nordic-aurora.svg`
- **Technical & Precision**: `isometric-cubes.svg`, `copper-topography.svg`, `golden-circuit.svg`, `blueprint-grid.svg`, `orbital-geometry.svg`, `drafting-vellum.svg`
- **Textured & Pattern**: `burgundy-corduroy.svg`, `sage-check.svg`, `linen-grid.svg`, `botanical-fern.svg`, `terrazzo-stone.svg`, `woven-herringbone.svg`

At render time, `compose_notebook_cover_svg` wraps each artwork inside an adaptive sharp-left / rounded-right front cover clip with a white right-side stacked-paper edge matching the notebook's actual aspect ratio (portrait, square, landscape, or custom) using `preserveAspectRatio="xMinYMid slice"` so the left spine never distorts. Rendered covers are cached at exact `1:1` physical pixel size in the bounded scale-aware LRU `CoverTextureCache` (`MAX_COVER_CACHE_ENTRIES = 128`, `MAX_COVER_CACHE_BYTES = 24 MiB`, `CUSTOM_COVER_CACHE_CAPACITY = 16`).




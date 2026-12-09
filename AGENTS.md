# AGENTS.md: PaperCraft Architectural Rules

PaperCraft is a cross-platform note-taking and handwriting application written in **pure Rust**, following a strict layered clean-room architecture.

## Current Scope

- **Drawing, Handwriting, Documents, Notebooks, Sync & Export Engine**: fountain/ball/brush/pencil/highlighter/eraser engines (including highlighter-only eraser mode), hardware stylus pressure/tilt/barrel-button/eraser-end support, stroke stabilization (1€ adaptive filter, Pulled-String, Exponential Moving Average, Gaussian window, StreamLine fairing, Circular Buffer arithmetic/Gaussian smoothing), Centripetal Catmull-Rom splines, kinematic tip prediction, freehand Draw & Hold shape recognition, positioned rich text boxes (formatting, lists, checkboxes, links), positioned raster images (file picker, clipboard paste, drag-and-drop), built-in stickers, geometric shapes (fill & border styles), rectangular & freeform lasso selection/transform with cross-page copy/paste, ruler, laser pointer, PDF import on a protected background layer, page size & orientation picker, built-in and custom paper templates, multi-page notebooks with folders/favorites/tags/bookmarks/batch actions, multi-format export (`.png`, `.svg`, `.pdf`, `.pcraft`, `.pcraftpkg`), optional self-hosted sync server (`papercraft-server-cli` CLI and `papercraft-server` system-tray control app), and client-side WebAssembly browser app (`papercraft-web`).
- **Alpha focus**: Keep the workspace extremely lightweight while validating the core concept with the community on Desktop and Web ahead of future mobile ports (Android/iOS).

## Workspace Layers (`cargo xtask layers`)

- **L0 Foundation chain**: `papercraft-geom` -> `papercraft-color` -> `papercraft-raster`
- **L0 Standalone**: `papercraft-tablet` (no workspace deps; the only crate permitting localized `unsafe` for OS pointer/tablet hooks)
- **L1 Document**: `papercraft-doc` (pure serializable data; large point buffers `Arc`-shared)
- **L2 Operations, Paint & Sync Protocol**: `papercraft-ops`, `papercraft-paint`, `papercraft-sync-protocol`
- **L3 Compositor & Format**: `papercraft-compose` (CPU oracle), `papercraft-format` (`.pcraft` JSON/binary format)
- **L4 Sync Client & Updater**: `papercraft-sync`, `papercraft-updater`
- **L5 Engine**: `papercraft-engine` (headless `Session` + command registry; every action is a command)
- **L6 UI Shell**: `papercraft-ui-egui` (thin `egui`/`eframe` shell; no UI crates permitted below L6)
- **Apps**: `papercraft` (desktop), `papercraft-server` (system-tray sync server control app), `papercraft-server-cli` (self-hosted CLI sync server), `papercraft-web` (WebAssembly), `papercraft-cli` (headless CLI), `xtask`

## Common Commands

- **Run desktop app**: `cargo run -p papercraft`
- **Run server tray app**: `cargo run -p papercraft-server`
- **Run web app (WebAssembly)**: `cargo xtask web` (or `cd apps/papercraft-web && trunk serve`), then open `http://127.0.0.1:8080` (prerequisites: `rustup target add wasm32-unknown-unknown` and `cargo install --locked trunk`)
- **Build web release bundle (`dist/`)**: `cargo xtask web-build` (or `cd apps/papercraft-web && trunk build --release`)
- **Run sync server**: `cargo run -p papercraft-server-cli -- serve --bind 127.0.0.1:8787`
- **Run CLI**: `cargo run -p papercraft-cli -- commands`
- **Local auto-update test server**: `cargo xtask update-dev-server --version 0.2.0` (serves local binaries and `latest.json` on `http://127.0.0.1:8799/latest.json` for safe testing via `PAPERCRAFT_UPDATE_MANIFEST_URL` and `PAPERCRAFT_UPDATE_CURRENT_VERSION`)
- **Verify layers & CI**: `cargo xtask layers` / `cargo xtask ci`

## Golden Rules

1. **Never crash**: Non-test code must never use `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `unreachable!()`.
2. **No `unsafe`**: Workspace forbids `unsafe_code`; only `papercraft-tablet` platform interop modules allow localized `unsafe` with `SAFETY:` comments.
3. **Hostile inputs**: Sanitize `NaN`/`Infinity`, guard division by zero, bound allocations and recursion.
4. **Everything is a command**: All user-visible document/tool mutations dispatch through `papercraft-engine` commands and must pass `panic_hunt`.
5. **No third-party app names**: Never mention external applications in code identifiers, comments, docstrings, metadata, or UI strings.

## Verification Workflow

1. **Finish sequential edits before heavy checks**: When handling multiple requests or queued follow-ups in sequence, keep applying all requested edits first; light, scoped checks (`cargo check -p <crate>` or a focused crate test) are fine when needed, while heavy workspace-wide commands wait until no pending requests remain.
2. **Use scoped checks for localized changes**: For small edits contained within one crate, verify with targeted checks (`cargo check -p <crate>`, `cargo test -p <crate>`) rather than running the full workspace suite.
3. **Save heavy CI commands for the final step**: Run `cargo xtask ci` (plus `wasm32-unknown-unknown` `check` and `clippy` for `papercraft-web` or shared UI/engine changes) only once at the very end when no further requests remain in the batch, and always before opening a PR, pushing `main`, or tagging a release (matching `.github/workflows/ci.yml`).

## Build Cache & Disk Hygiene

1. **Monitor `target/` growth across changes**: Cargo does not automatically garbage-collect stale build artifacts. Frequent `[workspace.package] version` bumps, alternating `cargo check` / `test` / `clippy` / `wasm32-unknown-unknown` / `release` profiles, and heavy GUI crates rapidly accumulate tens of gigabytes in `target/debug/incremental`, `target/debug/deps` (`.exe`, `.pdb`, `.rlib`, `.rmeta`), and `target/wasm32-unknown-unknown`. After substantial batches of edits, `Cargo.toml` version bumps, or `cargo xtask ci` / `web-build` runs, check `target/` disk usage and act when it grows excessive (e.g., `target/` >= **20 GB** or `incremental/` >= **10 GB**).
2. **Verify no multi-agent or concurrent build activity before cleaning**: Never run `cargo clean` or delete anything under `target/` until you confirm the workspace is idle and no other agent is sharing or relying on the build cache:
   - **Check in-session agents & tasks**: Confirm no subagents, background tasks, or active swarm workers are running or queued to build/test.
   - **Check active OS processes**: Inspect running processes (e.g., `Get-Process` on Windows) for active `cargo`, `rustc`, `rust-lld`, `link`, `trunk`, `xtask`, `papercraft`, `papercraft-server`, or `papercraft-server-cli` instances (including background `cargo` checks spawned by `rust-analyzer`).
   - **Check recent external writes in `target/`**: Inspect recent `LastWriteTime` entries in `target/debug/incremental` and `target/debug/deps` (e.g., modified within the last ~5–10 minutes) that were **not** produced by your own commands; recent writes indicate another conversation, agent, or terminal is actively working in the repo.
   - If any parallel agent, active build process, or recent external write is detected (or if uncertain), **do not clean `target/`**—report the bloat to the user and defer cleanup until all concurrent work finishes.
3. **Prefer targeted cleanup over cold rebuilds when safe**:
   - Once you confirm all agents and build processes are idle, prefer preserving reusable dependency caches when possible: run `cargo sweep -t 1` (if `cargo-sweep` is installed) or remove stale `target/debug/incremental` and `target/wasm32-unknown-unknown/debug/incremental` directories and orphaned artifacts from prior `Cargo.toml` versions.
   - Reserve a full `cargo clean` for severe bloat (e.g., `target/` >= **40 GB**) when no concurrent work is active, and note any cleanup performed in your final response.

## UI & UX Design Rules

1. **100% English UI**: Every user-visible string—button labels, tooltips, presets, explanations, dialogs, and status text—must be written in clear, concise English.
2. **Lucide SVG Icons**: Every tool and action uses a locally vendored outline SVG from Lucide (`crates/ui-egui/assets/icons/lucide/`), rendered through the semantic `Icon` registry in `crates/ui-egui/src/icons.rs`. Keep the set pinned to its documented version, preserve the upstream ISC license, use rounded 24×24 outline artwork, and tint icons from the active theme. Add only the SVGs needed by the app and update `docs/ICONOGRAPHY.md`; do not draw replacement icons directly with `egui::Painter` or introduce another icon library.
3. **3-Zone Uncluttered Toolbar, Left Pages Sidebar, Right Settings Drawer & Standard Modals**: The top toolbar is organized into three balanced zones (Left: Library, compact Notebook & page switcher; Center: writing tools, thickness dots, customizable quick color swatches & free HSV/RGB/Hex color picker popover; Right: undo/redo/clear, zoom, export modal toggle, and **Settings** toggle `S`), with no pen preset selector dropdown in the toolbar; the floating pen context tray includes a compact per-pen **Smoothing** pill (`Off` / `%`) opening a minimal percentage-only popover (`Off / Low / Med / High` + `0%–100%` strength slider) and a compact **Presets** pill opening a custom tool-style presets popover (tool, color, thickness, and smoothing combos). The left sidebar (`P`) keeps open notebook switching compact and centers on clean book-style visual page thumbnails; the right-hand Settings studio houses three tabs (`Pen` for stylus detection, hardware button shortcuts, and active pen reset; `Appearance`; `System`); and multi-step customization and file workflows (`New Notebook`, `Notebook Settings`, `Page & Paper Setup`, and `Export`) open through a unified centered modal architecture (`crates/ui-egui/src/modal.rs`).
4. **Arithmetic Circular-Buffer Handwriting Stabilization (Per Pen)**: Every writing pen uses the classic arithmetic mean circular-buffer stabilizer with C1 tail finalization (`ArithmeticBuffer10`, default `50%` / window `10`; `0%` maps to direct 1:1 tracking and `1%–100%` scales up to window `20`) adjusted exclusively via the floating pen context tray's percentage smoothing popover (`Off / Low / Med / High` + `0%–100%` slider) without exposing buffer counts or raw parameters in the UI. No smoothing preset/style cards, raw algorithm parameter tuning, or smoothing controls live in the Settings sidebar.
5. **Plain-English Inline Explanations**: Every setting card, preset, and control must include an inline, non-jargon subtitle explaining *what it adjusts* and *how it changes the feel of writing*.
6. **Clean Light & Dark Studio Themes**: Follow `crates/ui-egui/src/theme.rs` tokens (`UiTheme`, `Tokens::light()`, `Tokens::dark()`, `Tokens::for_theme`, `canvas_bg`, `toolbar_bg`, `panel_bg`, `field_bg`, `border`, `accent`, `accent_hover`, `accent_soft`, `text`, `text_muted`, `danger_fg`/`danger_border`/`danger_bg`) with rounded card containers (`section_card_header`, `card_frame`), generous spacing, and user-selectable Light/Dark switching via `theme.set` persisted in `studio_prefs.json`.
7. **Minimalist Canvas Controls & Percentage-Only Per-Pen Smoothing**: In the floating pen context tray, expose quick 1-click thickness dots/slider, a compact per-pen smoothing pill (`Off` or `%` opening an `Off / Low / Med / High` + `0%–100%` slider popover backed by the arithmetic circular buffer up to window `20`, default `50%` = `10`) persisted independently per pen in `UserStudioConfig` (`studio_prefs.json` / Web `localStorage` / Sync), and a compact **Presets** pill opening user-authored tool-style presets (`tool + color + thickness + smoothing` stored in `custom_presets`), with NO top-toolbar preset dropdown, NO smoothing controls in the Settings sidebar, and NO raw algorithm parameter or buffer-size controls.
8. **One-Time Onboarding Modals & Explicit Reactivation**: Every onboarding, welcome, and informational notice modal (`WelcomeBanner`, `FirstNotebookDataNotice`, `InfiniteTheme`, and any future automatic informational/notice modal) must appear only once per user (never automatically reappearing on normal app updates) by tracking a per-modal monotonic `*_seen_revision: u32` (alongside legacy `*_seen` / `*_seen_version` compatibility) in `GlobalSyncState` across Desktop, Web, and cross-tab IndexedDB merges; increment a modal's `*_NOTICE_REVISION` constant in `crates/sync/src/types.rs` only when explicitly asked to reactivate it for everyone in a future release.

## Release & Auto-Update Protocol

1. **Always interview the user before releasing**: Whenever the user asks to release, publish, deploy, or bump a version—or before pushing `main` or creating/pushing any `v*` tag—ALWAYS ask the user first how they want to proceed, covering:
   - **Release channel**:
     - `dev` only (save work in progress; no Web deploy, no GitHub Release, and no Desktop/Server auto-update);
     - `main` only without a tag (triggers `.github/workflows/pages.yml` to update the Web app at `web.papercraft.ink`, without triggering Desktop/Server auto-update);
     - **Pre-release tag** (`vX.Y.Z-rc.1` or any `v*` tag containing `-`): triggers `.github/workflows/release.yml` to build real binaries marked as a GitHub **Pre-release**, without changing `/releases/latest/download/latest.json` or notifying stable users;
     - **Public production release** (stable `vX.Y.Z` tag): fast-forwards `main` from `dev`, pushes `main`, and pushes tag `vX.Y.Z`, triggering `.github/workflows/release.yml` to publish binaries, `SHA256SUMS.txt`, and `latest.json` (automatically notifies installed Desktop and Server users). Keep public Git tags clean SemVer without `-alpha`/`-beta` suffixes (`v0.9.6`, `v0.10.0`, `v1.0.0`) so F-Droid, IzzyOnDroid, Obtainium, Discord, and auto-updaters accept them; lifecycle stage is derived automatically (`< 0.11.0` = Alpha, `0.11.x..0.99.x` = Beta, `>= 1.0.0` = Stable).
   - **Target version number** (patch, minor, or pre-release suffix).
   - **Execution preference**: whether the agent should run the git commit/merge/tag/push commands or only prepare and verify the files locally.
2. **Never push `main` or tags without explicit confirmation**: Never push to `main` or create/push a `v*` tag unless the user has explicitly selected that channel and confirmed.
3. **Keep version strings in sync with the tag**: Before creating any `vX.Y.Z` (or `vX.Y.Z-rc.N`) tag, update `[workspace.package] version` in `Cargo.toml` to match the tag version (preventing an infinite update loop where the newly downloaded binary still reports the old version), refresh `Cargo.lock`, update the macOS fallback `APP_VER` in `.github/workflows/release.yml`, and (for stable releases) update the version references in `README.md`. Never modify external dependency versions such as `winres = "0.1.12"`.
4. **Sign every release commit and tag**: Every `v*` release must have a signed commit and a signed annotated tag so GitHub shows the green **Verified** badge. Prefer `Cut Verified Release` (GitHub-signed commit + CI-signed tag) or local auto-signing (`git commit -S`, `git tag -s`, with `commit.gpgsign`/`tag.gpgsign` enabled). Never push an unsigned `v*` tag; `release.yml` auto-signs unsigned tags only when `SSH_SIGNING_KEY` is configured and fails when `REQUIRE_SIGNED_RELEASE_TAGS=true` / `REQUIRE_SIGNED_RELEASE_COMMITS=true`. Keep the signing workflows, actions, scripts, and docs synced on `main` and `dev`, and verify with `.github/scripts/verify_release_signatures.py`.
5. **Pre-release verification**: Before pushing `main` or any release tag, run `cargo xtask ci`, `cargo check --target wasm32-unknown-unknown -p papercraft-web --all-targets`, and `cargo clippy --target wasm32-unknown-unknown -p papercraft-web --all-targets --no-deps -- -D warnings`.
6. **AI-authored structured release notes**: Whenever preparing or publishing a release (e.g., `v0.8.4`, `v0.9.0`), after confirming the release plan:
   - Inspect the git history, commit subjects, and code diff since the previous tag (`git describe --tags --abbrev=0 --match "v*" HEAD`, `git log <prev_tag>..HEAD`, and `git diff <prev_tag>..HEAD`).
   - Author clean, user-friendly English release notes grouped under `**Features**`, `**Improvements**`, and `**Bug Fixes**` (omitting empty sections), describing actual user-facing changes rather than raw commit hashes, internal noise, or generic placeholders.
   - Keep bullet points concise and objective (short, scannable one-line summaries, consolidating minor related tweaks) so the rendered Discord announcement—including the title, section headers, `**Download:**`, and `**Try on the Web:**` footer—stays comfortably below Discord's `2000` UTF-16 character limit (ideally under `1600` UTF-16 characters, verified with `build_announcement` / `discord_length` in `.github/scripts/discord_release.py`) without dropping important items.
   - Create or update the GitHub Release (`gh release create`—using `--draft` if created before CI builds assets—or `gh release edit`, preserving `--prerelease` for `-*` tags) with those structured notes so `.github/workflows/release.yml` preserves them and `.github/workflows/discord-release.yml` immediately receives and posts them.

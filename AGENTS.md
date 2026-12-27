# AGENTS.md: PaperCraft Architectural Rules

PaperCraft is an offline-first, zero-telemetry note-taking and handwriting application written in **pure Rust**, following a strict layered clean-room architecture across Desktop, Web (WebAssembly), Android, and an optional self-hosted sync server.

## Workspace Layers (`cargo xtask layers`)

- **L0 Foundation**: `papercraft-geom` -> `papercraft-color` -> `papercraft-raster`; standalone `papercraft-tablet` (no workspace deps; sole crate permitting localized `unsafe` with `SAFETY:` comments for OS pointer/tablet hooks).
- **L1 Document**: `papercraft-doc` (serializable data; large point buffers `Arc`-shared).
- **L2 Operations, Paint & Protocol**: `papercraft-ops`, `papercraft-paint`, `papercraft-sync-protocol`.
- **L3 Compositor & Format**: `papercraft-compose` (CPU oracle), `papercraft-format` (`.pcraft` JSON/binary).
- **L4 Sync Client & Updater**: `papercraft-sync`, `papercraft-updater`.
- **L5 Engine**: `papercraft-engine` (headless `Session` + command registry; all user mutations are commands).
- **L6 UI Shell**: `papercraft-ui-egui` (thin `egui`/`eframe` shell; no UI crates permitted below L6).
- **Apps**: `papercraft` (desktop), `papercraft-server` (tray sync control), `papercraft-server-cli` (CLI sync server), `papercraft-web` (WASM), `papercraft-cli` (headless CLI), `xtask`.

## Common Commands

- **Desktop / Server tray / CLI**: `cargo run -p papercraft` | `cargo run -p papercraft-server` | `cargo run -p papercraft-cli -- commands`
- **Sync server (isolated)**: `cargo run -p papercraft-server-cli -- serve --bind 127.0.0.1:8787 --data-dir <temp_dir>` (always pass `--data-dir` outside the repo)
- **Web dev / release**: `cargo xtask web` (`http://127.0.0.1:8080`) | `cargo xtask web-build` (prereqs: `rustup target add wasm32-unknown-unknown`, `cargo install --locked trunk`)
- **Local update test server**: `cargo xtask update-dev-server --version 0.2.0` (`http://127.0.0.1:8799/latest.json`, tested via `PAPERCRAFT_UPDATE_MANIFEST_URL` and `PAPERCRAFT_UPDATE_CURRENT_VERSION`)
- **Layers & full CI**: `cargo xtask layers` | `cargo xtask ci`
- **WASM verification**: `cargo check --target wasm32-unknown-unknown -p papercraft-web --all-targets` and `cargo clippy --target wasm32-unknown-unknown -p papercraft-web --all-targets --no-deps -- -D warnings`

## Core Invariants

1. **Never crash**: Non-test code must never use `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `unreachable!()`.
2. **No `unsafe`**: Forbidden workspace-wide except `papercraft-tablet` platform interop modules with `SAFETY:` comments.
3. **Hostile inputs**: Sanitize `NaN`/`Infinity`, guard division by zero, and bound allocations and recursion.
4. **Everything is a command**: Dispatch all user-visible document/tool mutations through `papercraft-engine` commands and pass `panic_hunt`.
5. **No third-party app names**: Never mention external applications in code identifiers, comments, docstrings, metadata, or UI strings.
6. **Local-first & zero-telemetry**: Never add analytics, crash trackers, ad IDs, proprietary blobs, or unexpected background network calls. Network access is strictly limited to user-configured `papercraft-server` sync and opt-in GitHub Release update checks.
7. **Idiomatic pure Rust**: Keep changes minimal, aligned with layers L0-L6, free of dead code or unnecessary runtime dependencies, with resilient parsing/rendering (including LaTeX/math/`mhchem`), graceful fallbacks, and automated tests for new behavior or fixes.

## Persistence & Sync Compatibility

- **Additive user schemas**: Never break, corrupt, or silently reset user notebooks, packages, stickers, preferences, or sync state across Desktop, Web (`IndexedDB`/`localStorage`), Android, and Server. In `papercraft-doc`, `papercraft-format`, `papercraft-sync`, and `papercraft-engine`, use `#[serde(default)]` / `#[serde(default = "...")]` for new fields, keep `#[serde(alias = "...")]` and legacy variants/magic on renames, **never** add `#[serde(deny_unknown_fields)]` to persisted user data, and preserve JSON v1 and binary v2 `.pcraft` / `.pcraftpkg` / `StickerPack` decoders via versioned readers (`SCHEMA_VERSION`, `BINARY_VERSION`, `PACKAGE_VERSION`, `STICKER_PACK_VERSION`).
- **Atomic writes & idempotent migrations**: Guard upgrade migrations with monotonic `*_rev` tracking in `UserStudioConfig` / `GlobalSyncState` without overwriting user data. Persist files atomically via `papercraft_sync::write_bytes_atomic` (`.pcraft`, `studio_prefs.json`, `active_session.json`, `sync_manifest.json`). On parse errors or newer schemas, return an explicit error and preserve original disk bytes. Always add legacy-payload deserialization and roundtrip tests when changing persisted models.
- **Client/server version compatibility**: Because `apps/papercraft-server-cli/src/db.rs` deserializes and re-serializes documents and studio preferences on push, unknown fields on an older server can be silently dropped and `BINARY_VERSION` or wire changes can trigger rejections. Whenever touching `Document`, `UserStudioConfig`, `papercraft-format`, `papercraft-sync`, or `papercraft-sync-protocol`, test newer-client/older-server compatibility (and vice versa), bump `MIN_COMPATIBLE_SERVER_VERSION` or `PROTOCOL_VERSION` in `crates/sync-protocol/src/lib.rs` on any risk of field loss or rejection, and keep `/api/v1/health` (`ServerCompatibilityStatus`) enforced across Desktop, Web, and Android.

## Web IndexedDB Persistence Rules

1. **IPv6-safe scoped keys**: Parse `<workspace_key>::<item_id>` exclusively via `split_scoped_item_key` (`rsplit_once("::")`) and sanitize IDs (`sanitize_notebook_id`, `sanitize_trash_id` to `[A-Za-z0-9_-]`).
2. **Cross-tab locking & blob GC**: Serialize commits, legacy `localStorage` migrations, and orphan blob GC via `IDB_COMMIT_LOCK_NAME`. Whenever GC deletes a blob, atomically increment `StorageRevisionRegistry::blobs_gc_gen` in the same `readwrite` transaction and invalidate/refresh `known_blobs` before encoding commits when it advances.
3. **Read-only recovery**: Never overwrite corrupt `meta/"global"` or `meta/"schema"`, missing-global-with-orphans states, or records from a newer `DB_VERSION`; enter `storage_locked = true` and pause blob GC on any decode failure.
4. **Lifecycle & schema upgrades**: Attach `onversionchange` and `onclose` to `IdbDatabase`, handle `onblocked` explicitly, and add `old_version` migration blocks before bumping `DB_VERSION`.
5. **Quota deadlock prevention**: Under `QuotaExceededError`, newer deletions must cancel superseded `put_*` entries in `failed_delta` and flush ahead of blocked writes.
6. **Leak-free WASM timers & unload**: Never call `Closure::forget()` for timers; use RAII wrappers (`ManagedTimeout`, `ManagedInterval`), and keep `beforeunload` / `pagehide` synced with in-memory `Session` dirty state without unlocked revision overwrites when peer tabs are active.

## UI & UX Design Rules

1. **100% English UI & plain-English subtitles**: Every user-visible string must be clear, concise English. Every setting card, preset, and control must include a non-jargon inline subtitle explaining what it adjusts and how it affects writing feel.
2. **Vendored SVG icons & physical-pixel crispness**: Use only locally vendored `24x24` SVGs (Lucide in `crates/ui-egui/assets/icons/lucide/` with ISC license; canvas tools in `crates/ui-egui/assets/icons/tools/` and `outline/`) via the semantic `Icon` registry (`crates/ui-egui/src/icons.rs`, `apps/papercraft-server/src/icons.rs`), updating `docs/ICONOGRAPHY.md` on asset changes. Never draw replacement icons with `egui::Painter`, scale fixed textures via GPU, or call `painter.image` directly for icons or small UI badges. Render through `paint_icon` / `paint_icon_with_active` / `paint_icon_styled` (or `snap_icon_rect_to_pixels` + exact `1:1` physical-pixel rasterization / premultiplied `Lanczos3` downscaling for raster badges), route dynamic textures through the bounded scale-aware LRU `IconTextureCache`, and run icon crispness, stroke-continuity, and cache-eviction tests after changes.
3. **Studio layout & unified modals**:
   - **Top toolbar (3 zones)**: Left (Library, compact Notebook & page switcher); Center (writing tools, thickness dots, quick color swatches + HSV/RGB/Hex picker); Right (undo/redo/clear, zoom, export modal toggle, Settings toggle `S`).
   - **Sidebars & modals**: Left sidebar (`P`) keeps open-notebook switching compact around book-style page thumbnails; right Settings drawer has 3 tabs (`Pen` for stylus detection, hardware buttons, and active pen reset; `Appearance`; `System`); multi-step workflows (`New Notebook`, `Notebook Settings`, `Page & Paper Setup`, `Export`) use the unified centered modal architecture (`crates/ui-egui/src/modal.rs`).
4. **Minimalist canvas tray & per-pen smoothing**: Every writing pen uses `ArithmeticBuffer10` (arithmetic mean circular buffer with C1 tail finalization; default `50%` = window `10`, `0%` = direct `1:1`, `1%-100%` scales up to window `20`), persisted per pen in `UserStudioConfig` (`studio_prefs.json` / Web `localStorage` / Sync). Expose controls exclusively in the floating pen context tray: 1-click thickness dots/slider, a compact **Smoothing** pill (`Off` / `%` opening `Off / Low / Med / High` + `0%-100%` slider), and a compact **Presets** pill (`custom_presets`: tool, color, thickness, smoothing). Never add a top-toolbar preset dropdown, Settings-sidebar smoothing controls, or raw buffer/algorithm controls.
5. **Studio themes**: Follow `crates/ui-egui/src/theme.rs` tokens (`UiTheme`, `Tokens::light()`, `Tokens::dark()`, `Tokens::for_theme`), `section_card_header`, and `card_frame`, persisted via `theme.set` in `studio_prefs.json`.
6. **One-time onboarding modals**: `WelcomeBanner`, `FirstNotebookDataNotice`, `InfiniteTheme`, and any future automatic informational modals must appear only once per user via monotonic `*_seen_revision: u32` (preserving legacy `*_seen` / `*_seen_version`) in `GlobalSyncState` across Desktop, Web, and cross-tab IndexedDB merges. Increment `*_NOTICE_REVISION` in `crates/sync/src/types.rs` only when explicitly requested.

## Licensing, F-Droid & Reproducible Builds

- **Mandatory compliance on dependency/asset changes**: Whenever adding, updating, or removing any crate, package, font, icon, or external snippet, verify its SPDX license, upstream `NOTICE`/`FONT_NOTICE`/`COPYING` requirements, and compatibility with PaperCraft's permissive `MIT OR Apache-2.0` license, `deny.toml` (no copyleft-only crates), and F-Droid FOSS rules (keep default/FOSS Android Gradle dependencies free of proprietary SDKs).
- **Regenerate & synchronize attributions**: Run `python -B .github/scripts/generate_third_party_licenses.py` (verify with `--check`) and keep `THIRD-PARTY-LICENSES.md`, `NOTICE`, `ATTRIBUTION.md`, `README.md`, `deny.toml`, in-app credit modals (`crates/ui-egui/src/licenses_modal.rs`, `crates/ui-egui/src/inspector.rs`, `apps/papercraft-server/src/ui/settings.rs`), and notice bundles (`.github/workflows/pages.yml`, `.github/workflows/release.yml`) synchronized.
- **Reproducible Android builds**: Preserve `dependenciesInfo { includeInApk = false; includeInBundle = false }`, `vcsInfo { include = false }`, 16 KB page-size alignment, pinned Android Rust toolchain matching `distribution/android/fdroid/ink.papercraft.app.yml`, version sync (`prepare_release.py` / `android_release.py`), APK signing/ABI splits, and Fastlane metadata (`fastlane/metadata/android/en-US`, validated via `python -B .github/scripts/android_release.py validate-metadata --strict`).

## Testing, Verification & Disk Hygiene

- **Test placement & temp-dir isolation**: Put Rust unit tests in `#[cfg(test)]`, integration tests in `crates/<crate>/tests/*.rs` or `apps/<app>/tests/*.rs`, and CI script tests in `.github/scripts/test_*.py`. Automated tests must write exclusively to `std::env::temp_dir()` (unique per-test subdir cleaned up via RAII `Drop`) or Python `tempfile.TemporaryDirectory()`. Manual CLI/server runs must pass explicit `--data-dir` / output paths outside the repo.
- **Git cleanliness**: Never run blind `git add -A` / `git add .` or `git add -f` on ignored paths. Audit `git status` and `git status --ignored` after tests and remove stray outputs. Never track `papercraft-server-data/`, `server-data/`, `*.redb`, `server_meta.json`, `exports/`, `library/`, `dist/`, `notebook-exemplo/`, `server_control_config.json`, `test_output/`, `test-results/`, `*.log`, `*.tmp`, or `*.bak`.
- **Verification cadence**: Complete queued edits before heavy checks. Use scoped checks (`cargo check -p <crate>`, `cargo test -p <crate>`) for localized changes; run `cargo xtask ci`, `wasm32` `check`/`clippy`, and applicable Python license/release checks once at the end of a batch and before PRs, `main` pushes, or tags.
- **`target/` cache hygiene**: Check `target/` size after heavy batches, version bumps, or CI/web runs; act when `target/ >= 20 GB` or `incremental/ >= 10 GB`. Before deleting anything under `target/`, verify no subagents, background tasks, active build processes (`cargo`, `rustc`, `rust-lld`, `link`, `trunk`, `xtask`, `papercraft*`, `rust-analyzer`), or recent external writes (`LastWriteTime` within ~5-10 min) exist; if active or uncertain, report and defer. When idle, prefer `cargo sweep -t 1` or pruning stale `incremental/` and orphaned artifacts; reserve `cargo clean` for `target/ >= 40 GB` and note any cleanup performed.

## Release & Auto-Update Protocol

1. **Always interview before releasing**: Before releasing, deploying, bumping versions, pushing `main`, or creating/pushing any `v*` tag, ask the user for:
   - **Channel**: `dev` only (WIP, no deploy/release); `main` only without tag (triggers `pages.yml` Web deploy only); **Pre-release tag** (`vX.Y.Z-rc.N` or any `-*` tag, triggers `release.yml` as GitHub Pre-release without updating `latest.json`); or **Public release** (clean SemVer `vX.Y.Z`, fast-forwards `main` from `dev`, triggers `release.yml`, `SHA256SUMS.txt`, and `latest.json` auto-update; lifecycle derived automatically: `< 0.11.0` Alpha, `0.11.x..0.99.x` Beta, `>= 1.0.0` Stable).
   - **Target version** (patch, minor, or pre-release suffix).
   - **Execution preference** (run git/tag/push commands vs. prepare locally only).
   Never push `main` or tags without explicit confirmation.
2. **Sync versions**: Before tagging, update `[workspace.package] version` in `Cargo.toml`, refresh `Cargo.lock`, update macOS fallback `APP_VER` in `.github/workflows/release.yml`, and (for stable releases) update `README.md`. Never alter external dependency versions (e.g., `winres = "0.1.12"`).
3. **Signed commits & tags**: Every `v*` release requires a signed commit and signed annotated tag (`Cut Verified Release` preferred, or `git commit -S` / `git tag -s`). Never push unsigned `v*` tags; verify with `.github/scripts/verify_release_signatures.py`.
4. **Pre-release checks & structured release notes**: Run `cargo xtask ci` and `wasm32` `check`/`clippy`. Inspect `git log` and `git diff` since the last `v*` tag (`git describe --tags --abbrev=0 --match "v*" HEAD`) and author concise English user-facing notes under `**Features**`, `**Improvements**`, and `**Bug Fixes**` (omitting empty sections). Keep the rendered Discord announcement under `2000` UTF-16 chars (target `< 1600`, checked via `build_announcement` / `discord_length` in `.github/scripts/discord_release.py`). Create or update the GitHub Release via `gh release create` (`--draft` before CI assets exist, `--prerelease` for `-*` tags) or `gh release edit`.
5. **Post-push release monitoring**: Whenever executing a release, never stop monitoring or declare completion while any triggered workflow or commit check-run (`Release`, `CI`, `Deploy Web`, `Android APK`, and `Discord Release Announcement`) is still queued, running, cancelled, or failing. Keep actively monitoring with scheduled checks (never shell `sleep` loops) until 100% of commit check-runs pass (`success`) and the GitHub Release is published with all expected assets. If any job fails or is cancelled due to a transient GitHub Actions runner/infra issue (e.g., hosted runner acquisition timeout or network flake), automatically run `gh run rerun <run_id> --failed` and keep monitoring until green without stopping to ask. For real code, Clippy, or packaging failures (including cross-OS `CI` warnings/errors), immediately diagnose from job logs (scanning other OS logs for latent warnings too) and report/fix before declaring done.
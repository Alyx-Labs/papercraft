# PaperCraft Release & Store Distribution Guide

A practical reference covering versioning, clean Git tags, CI/CD release channels, Android keystore handling, FOSS/store onboarding (**Obtainium**, **IzzyOnDroid**, **F-Droid**, **Google Play**, **Samsung Galaxy Store**), and ready-to-use maintainer release commands.

> Related references:
> - [Android Release & Multi-Store Architecture](../distribution/android/README.md)
> - [Fastlane Store Metadata Rules](../fastlane/README.md)
> - [Web & GitHub Pages Deployment](GITHUB_PAGES.md)

---

## 1. Release Channels & What Each Action Triggers

| Action | Workflows Triggered | What Gets Published / Updated |
|---|---|---|
| **Push to `dev`** | [`.github/workflows/android.yml`](../.github/workflows/android.yml) | Runs Android Clippy checks, metadata validation, and uploads an ephemeral debug-signed test APK artifact. Does **not** deploy Web or publish a Release. |
| **Merge & push to `main` (no tag)** | [`ci.yml`](../.github/workflows/ci.yml), [`android.yml`](../.github/workflows/android.yml), [`pages.yml`](../.github/workflows/pages.yml) | Runs full Linux/Windows tests and WASM builds, and deploys `https://web.papercraft.ink/`. Does **not** create a GitHub Release or notify Desktop/Server/Android updaters. |
| **Push hyphenated tag (`vX.Y.Z-rc.1`)** | [`release.yml`](../.github/workflows/release.yml) | Builds all Desktop, Server, Web, and signed Android binaries as a GitHub **Pre-release**. Stable Desktop/Server `latest.json` feeds, Discord, F-Droid, IzzyOnDroid, Obtainium, and store uploads ignore pre-release tags. |
| **Push clean SemVer tag (`vX.Y.Z`)** | [`release.yml`](../.github/workflows/release.yml), [`discord-release.yml`](../.github/workflows/discord-release.yml), optional [`android-store-publish.yml`](../.github/workflows/android-store-publish.yml) | Publishes Desktop, Server, Web (`papercraft-web.zip`), signed Android `.apk` (plus `.aab` & symbols artifact), `SHA256SUMS.txt`, `latest.json`, `android-latest.json`, and the Discord release announcement. Auto-dispatch to Google Play / Galaxy Store runs only when `ENABLE_GOOGLE_PLAY_PUBLISH` or `ENABLE_GALAXY_STORE_PUBLISH` is set to `'true'`. |

---

## 2. Clean Tags, Version Bumps & Lifecycle Stages

### Clean Tag Rule (`vX.Y.Z` without hyphens)

Always use clean SemVer tags **without** `-alpha` or `-beta` suffixes (for example `v0.9.6`, `v0.10.0`, `v1.0.0`) for every public release:

- F-Droid (`UpdateCheckMode: Tags ^v[0-9]+\.[0-9]+\.[0-9]+$`), IzzyOnDroid, Obtainium, Discord announcements, and in-app updaters all ignore hyphenated pre-release tags.
- User-facing stage labels are derived automatically from the version number in [`crates/doc/src/lib.rs`](../crates/doc/src/lib.rs) and [`.github/scripts/discord_release.py`](../.github/scripts/discord_release.py):
  - **`< 0.10.0`** (`0.0.x–0.9.x`) -> **Alpha** (e.g. `v0.9.6-alpha` / `PaperCraft v0.9.6 Alpha`)
  - **`0.10.x–0.99.x`** -> **Beta** (e.g. `v0.10.0-beta` / `PaperCraft v0.10.0 Beta`)
  - **`>= 1.0.0`** -> **Stable** (e.g. `v1.0.0` / `PaperCraft v1.0.0`)
- Hyphenated tags (`vX.Y.Z-alpha.N`, `vX.Y.Z-beta.N`, `vX.Y.Z-rc.N`) remain reserved for private/opt-in GitHub **Pre-release** previews.

### Choosing `PATCH` vs. `MINOR` vs. `MAJOR`

- **PATCH (`vX.Y.Z` -> `vX.Y.(Z+1)`):** Bug fixes, security patches, and small polish (e.g. `0.10.0` -> `0.10.1`).
- **MINOR (`vX.Y.Z` -> `vX.(Y+1).0`):** Feature milestones, architectural upgrades, or stage transitions such as entering Beta (`0.9.6` -> `0.10.0`). Android `versionCode` supports `minor` and `patch` values from `0` to `99`.
- **MAJOR (`v0.x.y` -> `v1.0.0`):** Stable production release commitment.

---

## 3. Key Security & Store Readiness Checklist

### Release Keystore Hygiene

- Keep the Android release keystore (`*.keystore`) and its password **outside Git** in at least **two offline backups** (e.g. password manager + encrypted external drive).
- Once backed up securely, delete any plain-text credential notes from local disk.
- Do **not** upload production signing keys into development/PR workflows ([`.github/workflows/android.yml`](../.github/workflows/android.yml) uses ephemeral debug signing only).
- **Never delete or overwrite a published release APK** on GitHub Releases—F-Droid, IzzyOnDroid, and Obtainium pin exact APK hashes. Always increment the version and cut a new patch tag if a release needs a fix.

### Upgrade Notice for Android `<= 0.9.6` -> `0.10.0+`

- Releases `v0.9.6` and earlier were built before the persistent release keystore was configured and were signed with ephemeral CI debug certificates.
- Because Android refuses in-place upgrades across mismatched signing certificates, users upgrading from `<= 0.9.6` to `v0.10.0+` must export a `.pcraftpkg` backup (or sync via `papercraft-server`) and uninstall the old build once. From `v0.10.0` onward, all APK upgrades via GitHub Releases, Obtainium, IzzyOnDroid, and reproducible F-Droid builds install cleanly in place and preserve notebooks and settings.

### What Is Required for Android Store Channels

1. **GitHub Releases + Obtainium (no external account required):**
   - Publish a signed clean SemVer tag (e.g. `v0.10.0`) on GitHub.
   - Obtainium immediately tracks [`distribution/android/obtainium/papercraft.obtainium.json`](../distribution/android/obtainium/papercraft.obtainium.json).
2. **IzzyOnDroid (free GitLab account — one-time issue):**
   - Before tagging, add at least **2 screenshots** under `fastlane/metadata/android/en-US/images/phoneScreenshots/` (plus optional `tenInchScreenshots/` and `1024x500` `featureGraphic.png`) so `python -B .github/scripts/android_release.py validate-metadata --strict` passes cleanly.
   - After `v0.10.0` is live on GitHub Releases, open an inclusion issue at `https://gitlab.com/IzzyOnDroid/repo/-/issues` using [`distribution/android/izzyondroid/submission-issue.template.md`](../distribution/android/izzyondroid/submission-issue.template.md). Future releases sync automatically from GitHub tags.
3. **F-Droid (free GitLab account — one-time Merge Request):**
   - Publish a live Privacy Policy URL (e.g. `https://papercraft.ink/privacy`) adapted from [`distribution/android/PRIVACY_POLICY.template.md`](../distribution/android/PRIVACY_POLICY.template.md).
   - Ensure the target `vX.Y.Z` release has matching `apps/papercraft-android/android/version.properties` and screenshots in `fastlane/metadata/android/`.
   - Fill `AuthorEmail` and update `versionName`, `versionCode`, and `commit` in [`distribution/android/fdroid/ink.papercraft.app.yml`](../distribution/android/fdroid/ink.papercraft.app.yml), fork `https://gitlab.com/fdroid/fdroiddata`, place the file at `metadata/ink.papercraft.app.yml`, and open a Merge Request noting that [`LICENSE-brand.txt`](../apps/papercraft/assets/branding/LICENSE-brand.txt) explicitly authorizes unmodified official builds to retain PaperCraft branding. Because the recipe uses Reproducible Builds (`Binaries:` + `AllowedAPKSigningKeys:`), F-Droid ships APKs with the same signature as GitHub Releases, and automatically picks up future clean tags whenever `version.properties` is updated.
4. **Google Play Store & Samsung Galaxy Store (optional commercial stores):**
   - Disabled by default until you register the app (`ink.papercraft.app`), upload a 32-bit RGBA `512x512` `icon.png` / `1024x500` `featureGraphic.png` / screenshots, perform the initial manual console setup, and configure the secrets/variables documented in [`distribution/android/README.md`](../distribution/android/README.md).

---

## 4. Pre-Release Technical Checklist

Run these steps locally from the repository root before merging `main` and pushing a tag:

1. **Sync versions across the workspace** (`Cargo.toml` `[workspace.package] version`, `Cargo.lock`, macOS fallback `APP_VER` in [`.github/workflows/release.yml`](../.github/workflows/release.yml), and version references in [`README.md`](../README.md)).
2. **Sync Android version properties & changelog:**
   ```bash
   python -B .github/scripts/android_release.py sync-version
   python -B .github/scripts/android_release.py generate-changelog --tag vX.Y.Z --fastlane-out
   python -B .github/scripts/android_release.py validate-metadata
   ```
3. **Run full verification gates:**
   ```bash
   cargo xtask ci
   cargo check --target wasm32-unknown-unknown -p papercraft-web --all-targets
   cargo clippy --target wasm32-unknown-unknown -p papercraft-web --all-targets --no-deps -- -D warnings
   python -B -m unittest discover -s .github/scripts -p "test_*.py" -v
   ```
4. **Merge `dev` -> `main`, tag `vX.Y.Z`, and publish release notes** structured under `**Features**`, `**Improvements**`, and `**Bug Fixes**` (kept under Discord's 2000 UTF-16 character limit).

---

## 5. Maintainer Release Command Templates

Per [`AGENTS.md`](../AGENTS.md), releasing or pushing to `main` / `v*` requires explicit confirmation of the **channel**, **target version/bump**, and **git execution permission**. Use any of these templates directly in chat to specify everything in a single request:

- **Public production release — PATCH** *(e.g. bug fixes: `0.10.0 -> 0.10.1`)*:
  > Publish a public PATCH release: verify CI (`cargo xtask ci` and wasm32), bump version and Android metadata, commit on `dev`, fast-forward and push `main`, draft release notes, create and push the clean `vX.Y.Z` tag.
- **Public production release — MINOR** *(e.g. features / Beta milestone: `0.9.6 -> 0.10.0`)*:
  > Publish a public MINOR release (`0.10.0`): verify CI (`cargo xtask ci` and wasm32), sync version (`Cargo.toml`, `README.md`, `version.properties`, changelogs), commit on `dev`, fast-forward and push `main`, draft release notes, create and push `v0.10.0`.
- **Public production release — MAJOR** *(e.g. stable milestone: `1.0.0`)*:
  > Publish a public MAJOR release (`1.0.0`): verify CI (`cargo xtask ci` and wasm32), sync version and metadata, commit on `dev`, fast-forward and push `main`, draft release notes, create and push `v1.0.0`.
- **Web deploy only (`main` without tag — updates `web.papercraft.ink`):**
  > Deploy `main` only (Web update without creating a tag or public release): verify CI, commit on `dev`, fast-forward `main`, and push `main`.
- **Preview Pre-release (`vX.Y.Z-rc.1` — no stable updater/Discord/store triggers):**
  > Publish pre-release `v0.10.0-rc.1`: verify CI, sync version as `0.10.0-rc.1`, create the pre-release tag and GitHub Pre-release without updating stable `latest.json` or F-Droid feeds.

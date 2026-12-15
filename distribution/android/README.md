# Android Release & Multi-Store Distribution Architecture

PaperCraft (`applicationId`: **`ink.papercraft.app`**, `minSdk`: `26`, `targetSdk`: `35`) is structured so every tagged GitHub Release powers open-source Android channels out of the box and can opt into Google Play Store and Samsung Galaxy Store without altering existing Desktop, Web, or Sync Server workflows.

> For the complete channel overview (`dev`, `main`, tags, lifecycle stages, and pre-release checklists), see [Release & Store Distribution Guide](../../docs/RELEASING.md).

---

## 1. Distribution Channels Overview

| Channel | Source / Artifact | Signing Key | Automation Mechanism |
|---|---|---|---|
| **GitHub Releases** | `papercraft-<ver>-android-arm64-v8a.apk` + `android-latest.json` | Developer Release Keystore (`.keystore` / `.jks`) | `.github/workflows/release.yml` on tag push (`v*`) |
| **Obtainium** | GitHub Releases (`papercraft-<ver>-android-arm64-v8a.apk`) | Developer Release Keystore (verified on device) | [`obtainium/papercraft.obtainium.json`](obtainium/papercraft.obtainium.json) |
| **F-Droid** | Built from source at Git tag + `fastlane/metadata/android/` | Reproducible build matching Developer Keystore (or F-Droid key) | [`fdroid/ink.papercraft.app.yml`](fdroid/ink.papercraft.app.yml) |
| **Google Play Store** *(future)* | Signed `.aab` + `mapping.txt` + native symbols + `whatsnew-<locale>` | Google Play Upload Key (Play App Signing enabled) | `.github/workflows/android-store-publish.yml` (`r0adkll/upload-google-play@v1`) |
| **Samsung Galaxy Store** *(future)* | Signed `.apk` + Seller Portal listing | Developer Release Keystore | `.github/workflows/android-store-publish.yml` (`fastlane galaxy_upload`) |

> [!IMPORTANT]
> **Separate update manifest (`android-latest.json`):**
> Desktop and Server apps read `latest.json` using a strict `AssetFormat` enum (`exe`, `appimage`, `binary`, `macos-app-tar-gz`). Android release metadata is written to a separate sidecar file **`android-latest.json`** so existing Desktop/Server updaters are never broken.

---

## 2. Keystore Creation & Key Management Strategy

### Recommended Key Strategy
1. **Direct / FOSS Keystore (`ANDROID_KEYSTORE_BASE64`)**:
   Used for **GitHub Releases**, **Obtainium**, **F-Droid reproducible builds**, and **Samsung Galaxy Store**. Never lose this keystore and never rotate it casually—F-Droid and Android itself pin its SHA-256 certificate fingerprint.
2. **Google Play App Signing**:
   - **Option A (Upload Key — Recommended):** Enroll in Google Play App Signing and use a separate upload keystore in `ANDROID_PLAY_UPLOAD_KEYSTORE_BASE64` (falls back to `ANDROID_KEYSTORE_BASE64` if omitted). Google re-signs Play Store deliveries with its own Play App Signing key, so Play Store APKs and GitHub/F-Droid APKs will naturally have different signing certificates.
   - **Option B (Same Key everywhere):** Export and upload your existing key via Google Play PEPK tool during Play Console setup so direct GitHub/F-Droid and Play Store builds share one signature.

> [!NOTE]
> **Upgrade transition from `<= 0.9.6`:**
> Releases `v0.9.6` and earlier were built before the persistent release keystore was configured and were signed with ephemeral debug certificates. Users updating from `<= 0.9.6` to the first release signed with the permanent release keystore (`v0.10.0+`) must export a `.pcraftpkg` backup and uninstall the old build once; all subsequent updates across GitHub Releases, Obtainium, and F-Droid reproducible builds will install cleanly in place without data loss.

### Generate a Release Keystore (`keytool`)
Run once in a secure local folder (never commit `.keystore` / `.jks` files to Git):

```bash
keytool -genkeypair -v \
  -keystore papercraft-release.keystore \
  -alias papercraft \
  -keyalg RSA -keysize 4096 \
  -validity 10000
```

Back up the `.keystore` file, alias, store password, and key password into at least two offline password managers / hardware backups.

### Extract SHA-256 Certificate Fingerprint (for F-Droid)
```bash
# Preferred (from the signed APK itself):
apksigner verify --print-certs papercraft-0.9.6-android-arm64-v8a.apk

# Or directly from the keystore:
keytool -list -v -keystore papercraft-release.keystore -alias papercraft
```
Record the **64-character lowercase hex SHA-256 digest** (strip colons `:` if printed by `keytool`).

### Encode Keystore to Base64 for GitHub Secrets
- **PowerShell (Windows):**
  ```powershell
  [Convert]::ToBase64String([IO.File]::ReadAllBytes(".\papercraft-release.keystore")) | Set-Clipboard
  ```
- **Bash (Linux / macOS):**
  ```bash
  base64 -w 0 papercraft-release.keystore
  ```

---

## 3. GitHub Secrets & Repository Variables

Configure these in **GitHub Repository -> Settings -> Secrets and variables -> Actions**.

### Secrets (Required for Signed Releases)
| Secret Name | Purpose | Required For |
|---|---|---|
| `ANDROID_KEYSTORE_BASE64` | Base64-encoded `.keystore` / `.jks` file | Signed APKs (GitHub Releases, Obtainium, F-Droid, Galaxy) |
| `ANDROID_KEYSTORE_PASSWORD` | Keystore password | Signed APKs |
| `ANDROID_KEY_ALIAS` | Key alias inside the keystore (e.g. `papercraft`) | Signed APKs |
| `ANDROID_KEY_PASSWORD` | Private key password | Signed APKs |

### Secrets & Variables (Opt-In Commercial Stores & Release Controls)
| Name | Kind | Purpose |
|---|---|---|
| `ANDROID_REQUIRE_SIGNED_RELEASE` | Variable | Set `'true'` once keystore secrets are added so tag releases fail fast if signing secrets are missing |
| `ANDROID_RUST_TOOLCHAIN` | Variable | Optional exact Rust version (e.g. `1.95.0`) pinned for reproducible F-Droid builds |
| `ANDROID_ABIS` | Variable | Comma-separated ABIs (default `arm64-v8a`; e.g. `arm64-v8a,x86_64`) |
| `ANDROID_BUILD_AAB` | Variable | Set `'true'` (default when signed) to build `.aab` + symbols as Actions artifact `android-play-bundle` |
| `ANDROID_ATTACH_AAB_TO_RELEASE` | Variable | Optional `'true'` to attach `.aab` directly to GitHub Releases (defaults to Actions-only so user Releases stay clean) |
| `ENABLE_GOOGLE_PLAY_PUBLISH` | Variable | Set `'true'` to auto-run Google Play deploy when a GitHub Release is published |
| `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` | Secret | Raw JSON string of Google Cloud Service Account with Play Android Developer permissions |
| `ANDROID_PLAY_UPLOAD_KEYSTORE_BASE64` | Secret | Optional dedicated Google Play Upload Keystore (falls back to `ANDROID_KEYSTORE_*` when omitted) |
| `ANDROID_PLAY_UPLOAD_KEYSTORE_PASSWORD` | Secret | Optional upload keystore password |
| `ANDROID_PLAY_UPLOAD_KEY_ALIAS` | Secret | Optional upload key alias |
| `ANDROID_PLAY_UPLOAD_KEY_PASSWORD` | Secret | Optional upload key password |
| `ENABLE_GALAXY_STORE_PUBLISH` | Variable | Set `'true'` to auto-run Samsung Galaxy Store upload when a GitHub Release is published |
| `GALAXY_STORE_CONTENT_ID` | Variable | 12-digit App Content ID from Samsung Seller Portal |
| `GALAXY_STORE_SERVICE_ACCOUNT_ID` | Secret | Samsung Content Publish API Service Account ID |
| `GALAXY_STORE_ACCESS_TOKEN` | Secret | Access token for Samsung Content Publish API (`fastlane-plugin-galaxystore`) |

---

## 4. Versioning & Release Workflow

1. **Single source of truth (`Cargo.toml`):**
   `[workspace.package] version` (e.g. `0.9.6`) drives Gradle `versionName` and deterministic `versionCode`:
   $$\text{versionCode} = \text{major} \times 1\,000\,000 + \text{minor} \times 10\,000 + \text{patch} \times 100 + \text{preOffset}$$
   where `alpha[.N]` -> `1..39`, `beta[.N]` -> `40..79`, `rc[.N]` -> `80..98`, stable -> `99` (so `0.9.6-rc.1` = `90681`, `0.9.6` = `90699`).
2. **Keep public Git tags clean (`vX.Y.Z` without hyphens):**
   Always tag public releases cleanly (`v0.9.6`, `v0.10.0`, `v1.0.0`) because F-Droid, Obtainium, Discord, and auto-updaters ignore hyphenated pre-release tags (`-alpha`, `-beta`, `-rc.1`). User-facing stage labels are derived automatically from the version number (`< 0.11.0` = Alpha, `0.11.x–0.99.x` = Beta, `>= 1.0.0` = Stable).
3. **Sync `version.properties` & changelog before tagging:**
   ```bash
   python .github/scripts/android_release.py sync-version
   python .github/scripts/android_release.py generate-changelog --tag v0.9.6 --fastlane-out
   python .github/scripts/android_release.py validate-metadata
   ```
4. **Never replace published APK assets on GitHub Releases:**
   Obtainium and F-Droid pin release hashes and signing keys. If a published tag needs a fix, always bump the version (`Cargo.toml` + `version.properties`) and cut a new tag.

---

## 5. Reproducible Builds, Page Alignment & Policy Notes

- **16 KB Page-Size Alignment:** [`apps/papercraft-android/build.rs`](../../apps/papercraft-android/build.rs) passes `-Wl,-z,max-page-size=16384` for `aarch64-linux-android` and `x86_64-linux-android` on NDK r27, verified in CI via `llvm-readelf -l`.
- **No non-FOSS signing/metadata blocks:** [`apps/papercraft-android/android/app/build.gradle.kts`](../../apps/papercraft-android/android/app/build.gradle.kts) sets `dependenciesInfo { includeInApk = false; includeInBundle = false }` and `vcsInfo { include = false }`.
- **Deterministic Rust paths:** CI builds pass `--remap-path-prefix` so workspace and Cargo registry paths do not leak into `.so` binaries.
- **`applicationId` permanence:** `ink.papercraft.app` becomes immutable on every Android store once published. Confirm it matches your long-term domain ownership before your first store submission (macOS desktop bundles currently use `com.alyxlabs.papercraft`).
- **Trademark (`LICENSE-brand.txt`):** Brand artwork and names in [`apps/papercraft/assets/branding/LICENSE-brand.txt`](../../apps/papercraft/assets/branding/LICENSE-brand.txt) already explicitly permit unmodified official PaperCraft builds. Mention this clearly in your F-Droid inclusion MR so reviewers confirm official builds are authorized to retain PaperCraft branding.
- **Cleartext LAN sync (`network_security_config.xml`):** [`apps/papercraft-android/android/app/src/main/res/xml/network_security_config.xml`](../../apps/papercraft-android/android/app/src/main/res/xml/network_security_config.xml) permits HTTP so users can sync over a local LAN or encrypted mesh VPN to their own `papercraft-server`. Google Play Console may show an informational warning; explain that it is strictly for user-configured self-hosted LAN/VPN servers.
- **Obtainium 1-Click Install Link:** `README.md` uses the self-hosted official badge (`obtainium/badge_obtainium.png`) wrapped in `https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/<url-encoded-single-app-json>` generated from `obtainium/papercraft.obtainium.json` (falling back to Obtainium's install prompt when Obtainium is not yet installed). Whenever `obtainium/papercraft.obtainium.json` changes, regenerate and update the encoded `r=` payload in `README.md`.
- **F-Droid Package & Badge:** PaperCraft is listed on F-Droid at [https://f-droid.org/packages/ink.papercraft.app/](https://f-droid.org/packages/ink.papercraft.app/). `README.md` uses `fdroid/badge_fdroid.png`, trimmed from the official F-Droid badge (`https://f-droid.org/badge/get-it-on.png`, `CC-BY-SA-3.0`) to `564×168` px so it aligns evenly beside `obtainium/badge_obtainium.png`.

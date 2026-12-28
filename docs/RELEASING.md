# PaperCraft Release & Store Distribution Guide

A practical reference covering versioning, clean Git tags, CI/CD release channels, Android keystore handling, FOSS/store onboarding (**Obtainium**, **F-Droid**, **Google Play**, **Samsung Galaxy Store**), and ready-to-use maintainer release commands.

> Related references:
> - [Android Release & Multi-Store Architecture](../distribution/android/README.md)
> - [Fastlane Store Metadata Rules](../fastlane/README.md)
> - [Web & GitHub Pages Deployment](GITHUB_PAGES.md)

---

## 1. Release Channels & What Each Action Triggers

| Action | Workflows Triggered | What Gets Published / Updated |
|---|---|---|
| **Push to `dev`** | *(none)* | No automatic workflows run on branch push; run [`.github/workflows/android.yml`](../.github/workflows/android.yml) via **Run workflow** (or open a PR) if you want an ephemeral debug-signed test APK artifact. Does **not** deploy Web or publish a Release. |
| **Merge & push to `main` (no tag)** | [`main-check.yml`](../.github/workflows/main-check.yml) | Runs a fast (~10–20s) Ubuntu sanity check (version sync, release script tests, strict Android metadata validation) so GitHub always displays a commit status dot on `main` without burning runner minutes. Heavy [`ci.yml`](../.github/workflows/ci.yml) and [`android.yml`](../.github/workflows/android.yml) run only on `pull_request` or manual `workflow_dispatch`. Does **not** deploy Web automatically (run [`pages.yml`](../.github/workflows/pages.yml) via **Run workflow** if you need a standalone Web deploy), create a GitHub Release, or notify Desktop/Server/Android updaters. |
| **Push hyphenated tag (`vX.Y.Z-rc.1`)** | [`release.yml`](../.github/workflows/release.yml) | Runs the `verify` quality gate (version sync, `fmt`, `layers`, `clippy`, workspace tests, licenses, `cargo deny check`, and release script tests) in parallel with Desktop, Server, Web, and signed Android builds, then publishes a GitHub **Pre-release**. Stable Desktop/Server `latest.json` feeds, GitHub Pages (`deploy_web`), Discord, F-Droid, Obtainium, and store uploads ignore pre-release tags. |
| **Push clean SemVer tag (`vX.Y.Z`)** | [`release.yml`](../.github/workflows/release.yml) (incl. `verify` & `deploy_web`), [`discord-release.yml`](../.github/workflows/discord-release.yml), optional [`android-store-publish.yml`](../.github/workflows/android-store-publish.yml) | Runs the `verify` quality gate alongside Desktop, Server, Web (`papercraft-web.zip`), and signed Android `.apk` (plus `.aab` & symbols artifact) builds, then publishes `SHA256SUMS.txt`, `latest.json`, `android-latest.json`, deploys `https://web.papercraft.ink/`, and queues the Discord release announcement once every build, check, and release upload succeeds. Auto-dispatch to Google Play / Galaxy Store runs only when `ENABLE_GOOGLE_PLAY_PUBLISH` or `ENABLE_GALAXY_STORE_PUBLISH` is set to `'true'`. |
| **Run `Cut Verified Release` (`workflow_dispatch`)** | [`cut-release.yml`](../.github/workflows/cut-release.yml) → [`release.yml`](../.github/workflows/release.yml) | Bumps workspace versions (`Cargo.toml`, `Cargo.lock`, `version.properties`, `README.md`), commits via GitHub's native GraphQL `createCommitOnBranch` API (**Verified** by GitHub), creates/signs the `v*` tag, and dispatches the full release pipeline from the tag ref (which also deploys `https://web.papercraft.ink/` after publishing). Available from `main` and `dev` via the `target_branch` input. |

---

## 2. Clean Tags, Version Bumps & Lifecycle Stages

### Clean Tag Rule (`vX.Y.Z` without hyphens)

Always use clean SemVer tags **without** `-alpha` or `-beta` suffixes (for example `v0.9.6`, `v0.10.0`, `v1.0.0`) for every public release:

- F-Droid (`UpdateCheckMode: Tags ^v[0-9]+\.[0-9]+\.[0-9]+$`), Obtainium, Discord announcements, and in-app updaters all ignore hyphenated pre-release tags.
- User-facing stage labels are derived automatically from the version number in [`crates/doc/src/lib.rs`](../crates/doc/src/lib.rs) and [`.github/scripts/discord_release.py`](../.github/scripts/discord_release.py):
  - **`< 0.11.0`** (`0.0.x–0.10.x`) -> **Alpha** (e.g. `v0.10.0-alpha` / `PaperCraft v0.10.0 Alpha`)
  - **`0.11.x–0.99.x`** -> **Beta** (e.g. `v0.11.0-beta` / `PaperCraft v0.11.0 Beta`)
  - **`>= 1.0.0`** -> **Stable** (e.g. `v1.0.0` / `PaperCraft v1.0.0`)
- Public GitHub Release titles append `RELEASE_TITLE_SUFFIX` (currently `Beta`, e.g. `PaperCraft v0.11.1 Beta`) in [`.github/workflows/release.yml`](../.github/workflows/release.yml) while keeping the Git tag, `Cargo.toml`, updater manifests, and Discord logic unchanged; set `RELEASE_TITLE_SUFFIX: ""` to drop the suffix when PaperCraft is no longer in Beta.
- Hyphenated tags (`vX.Y.Z-alpha.N`, `vX.Y.Z-beta.N`, `vX.Y.Z-rc.N`) remain reserved for private/opt-in GitHub **Pre-release** previews.

### Choosing `PATCH` vs. `MINOR` vs. `MAJOR`

- **PATCH (`vX.Y.Z` -> `vX.Y.(Z+1)`):** Bug fixes, security patches, and small polish (e.g. `0.10.0` -> `0.10.1`).
- **MINOR (`vX.Y.Z` -> `vX.(Y+1).0`):** Feature milestones, architectural upgrades, or stage transitions such as entering Beta (`0.10.0` -> `0.11.0`). Android `versionCode` supports `minor` and `patch` values from `0` to `99`.
- **MAJOR (`v0.x.y` -> `v1.0.0`):** Stable production release commitment.

---

## 3. Key Security & Store Readiness Checklist

### Release Keystore Hygiene

- Keep the Android release keystore (`*.keystore`) and its password **outside Git** in at least **two offline backups** (e.g. password manager + encrypted external drive).
- Once backed up securely, delete any plain-text credential notes from local disk.
- Do **not** upload production signing keys into development/PR workflows ([`.github/workflows/android.yml`](../.github/workflows/android.yml) uses ephemeral debug signing only).
- **Never delete or overwrite a published release APK** on GitHub Releases—F-Droid and Obtainium pin exact APK hashes. Always increment the version and cut a new patch tag if a release needs a fix.

### Upgrade Notice for Android `<= 0.9.6` -> `0.10.0+`

- Releases `v0.9.6` and earlier were built before the persistent release keystore was configured and were signed with ephemeral CI debug certificates.
- Because Android refuses in-place upgrades across mismatched signing certificates, users upgrading from `<= 0.9.6` to `v0.10.0+` must export a `.pcraftpkg` backup (or sync via `papercraft-server`) and uninstall the old build once. From `v0.10.0` onward, all APK upgrades via GitHub Releases, Obtainium, and reproducible F-Droid builds install cleanly in place and preserve notebooks and settings.

### What Is Required for Android Store Channels

1. **GitHub Releases + Obtainium (no external account required):**
   - Publish a signed clean SemVer tag (e.g. `v0.10.0`) on GitHub.
   - Obtainium immediately tracks [`distribution/android/obtainium/papercraft.obtainium.json`](../distribution/android/obtainium/papercraft.obtainium.json).
2. **F-Droid (free GitLab account — one-time Merge Request):**
   - Keep the live Privacy Policy available at [`https://www.papercraft.ink/privacy/`](https://www.papercraft.ink/privacy/), sourced from [`PRIVACY.md`](../PRIVACY.md) and [`apps/papercraft-web/privacy/index.html`](../apps/papercraft-web/privacy/index.html).
   - Before tagging, add at least **2 screenshots** under `fastlane/metadata/android/en-US/images/phoneScreenshots/` (plus optional `tenInchScreenshots/` and `1024x500` `featureGraphic.png`) so `python -B .github/scripts/android_release.py validate-metadata --strict` passes cleanly.
   - Ensure the target `vX.Y.Z` release has matching `apps/papercraft-android/android/version.properties`.
   - Fill `AuthorEmail` and update `versionName`, `versionCode`, and `commit` in [`distribution/android/fdroid/ink.papercraft.app.yml`](../distribution/android/fdroid/ink.papercraft.app.yml), fork `https://gitlab.com/fdroid/fdroiddata`, place the file at `metadata/ink.papercraft.app.yml`, and open a Merge Request noting that [`LICENSE-brand.txt`](../apps/papercraft/assets/branding/LICENSE-brand.txt) explicitly authorizes unmodified official builds to retain PaperCraft branding. Because the recipe uses Reproducible Builds (`Binaries:` + `AllowedAPKSigningKeys:`), F-Droid ships APKs with the same signature as GitHub Releases, and automatically picks up future clean tags whenever `version.properties` is updated.
3. **Google Play Store & Samsung Galaxy Store (optional commercial stores):**
   - Disabled by default until you register the app (`ink.papercraft.app`), upload a 32-bit RGBA `512x512` `icon.png` / `1024x500` `featureGraphic.png` / screenshots, perform the initial manual console setup, and configure the secrets/variables documented in [`distribution/android/README.md`](../distribution/android/README.md).

### Coordinated Android Release Toolchain & F-Droid Reproducible Builds

- **Day-to-day development stays unpinned:** Local development, Desktop/Web release jobs, and regular CI workflows (including [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) and [`.github/workflows/android.yml`](../.github/workflows/android.yml)) continue tracking `stable` (or any recent local Rust toolchain satisfying `Cargo.toml` MSRV).
- **Only the Android release job is pinned:** In [`.github/workflows/release.yml`](../.github/workflows/release.yml), the `android` job resolves the compiler via `ANDROID_RUST_TOOLCHAIN` with an explicit fallback to **`1.100.1`** (instead of `stable`) so the compiled `.so` and APK match the F-Droid build environment bit-for-bit (`fdroid/fdroiddata` MR `!61446`, [`distribution/android/fdroid/ink.papercraft.app.yml`](../distribution/android/fdroid/ink.papercraft.app.yml)).
- **Coordinated Rust version bump workflow (when raising the minimum/release Rust version later):**
  1. Ensure `Cargo.toml` (`[workspace.package] rust-version`) and all crates/dependencies build cleanly on the new target Rust version (for example `1.X.Y`).
  2. Update the **`ANDROID_RUST_TOOLCHAIN`** repository variable in **GitHub Repository -> Settings -> Secrets and variables -> Actions -> Variables** (and update the default fallback in [`.github/workflows/release.yml`](../.github/workflows/release.yml) to `1.X.Y`) **before** tagging the next `vX.Y.Z` release.
  3. Update `rustup toolchain install` and `rustup default` in [`distribution/android/fdroid/ink.papercraft.app.yml`](../distribution/android/fdroid/ink.papercraft.app.yml) and open a matching Merge Request in `https://gitlab.com/fdroid/fdroiddata` updating `metadata/ink.papercraft.app.yml` (`rustup toolchain install 1.X.Y --profile minimal` / `rustup default 1.X.Y`) so F-Droid's reproducible build verification stays aligned with GitHub Releases.

---

## 4. Verified Commits, Tags & Releases (GitHub Green "Verified" Badge)

GitHub evaluates signatures at display time. Once the matching public key is registered as a **Signing Key** on the account, every commit and tag signed with that key shows the green **Verified** badge.

### How GitHub Verifies Each Object

- **Release commits:** The commit object itself must be signed. A signature cannot be added later without rewriting the commit, because the signature is part of the SHA. Use `git commit -S` locally or let [`github_verified_commit.py`](../.github/scripts/github_verified_commit.py) create the commit through GitHub's GraphQL `createCommitOnBranch` mutation, which GitHub signs (`web-flow`, GPG key `B5690EEEBB952194`).
- **Annotated release tags (`vX.Y.Z`):** GitHub's API cannot sign tag objects on your behalf. Create them with `git tag -s` using a registered **Signing Key**, or let [`cut-release.yml`](../.github/workflows/cut-release.yml) / [`release.yml`](../.github/workflows/release.yml) sign them with `SSH_SIGNING_KEY`.
- **Lightweight tags:** They have no tag object to sign. GitHub falls back to the commit verification, so a lightweight tag is only "Verified" when its commit is verified.

### Verified Release Paths

| Path | Commit | Tag | When to use |
|---|---|---|---|
| **Cut Verified Release** (`workflow_dispatch`) | GitHub-signed via GraphQL | CI-signed annotated tag (`SSH_SIGNING_KEY`) | Recommended for releases from `dev` or `main` |
| **Local release commands** | `git commit -S` (or `commit.gpgsign=true`) | `git tag -s` (or `tag.gpgsign=true`) | When cutting a release from a local checkout |
| **`release.yml` fallback** | Must already be verified | Auto-signs an unsigned pushed tag when `SSH_SIGNING_KEY` is configured | Safety net for manually pushed tags |

The `Cut Verified Release` workflow must exist on the default branch (`main`) to appear in the Actions UI. It is kept in sync on `main` and `dev`; its `target_branch` input selects where the verified commit and signed tag are created. The workflow then dispatches `release.yml` from the tag ref, so the same flow works on both branches without requiring `workflow_call` support in `release.yml`.

### Required CI Secrets & Variables

Configure these in **GitHub Repository -> Settings -> Secrets and variables -> Actions**:

| Name | Kind | Purpose |
|---|---|---|
| `SSH_SIGNING_KEY` | Secret | Unencrypted Ed25519 private key used by CI to sign release tags (register the `.pub` half as a **Signing Key**) |
| `SIGNING_GIT_EMAIL` | Variable or Secret | Verified email on the GitHub account that owns the public signing key |
| `SIGNING_GIT_NAME` | Variable *(optional)* | Tagger display name (defaults to `PaperCraft Release`) |
| `GPG_PRIVATE_KEY` | Secret *(alternative)* | Armored GPG private key if using GPG instead of SSH |
| `GPG_PASSPHRASE` | Secret *(optional)* | Passphrase for `GPG_PRIVATE_KEY` |
| `AUTO_SIGN_UNSIGNED_RELEASE_TAGS` | Variable *(optional)* | Defaults to `'true'`; set `'false'` to prevent `release.yml` from signing unsigned pushed tags |
| `REQUIRE_SIGNED_RELEASE_TAGS` | Variable *(optional)* | Set `'true'` to fail release publishing if the tag has no cryptographic signature |
| `REQUIRE_SIGNED_RELEASE_COMMITS` | Variable *(optional)* | Set `'true'` to fail release publishing if GitHub does not report the release commit as verified |

PowerShell setup from the repository root:

```powershell
# Register the public half as a Signing Key first:
# Settings -> SSH and GPG keys -> New SSH key -> Key type: Signing Key
Get-Content "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing.pub"

# Store the private half for CI tag signing (read from stdin):
Get-Content "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing" -Raw | gh secret set SSH_SIGNING_KEY

gh variable set SIGNING_GIT_EMAIL --body "your-verified-github-email@example.com"
gh variable set SIGNING_GIT_NAME --body "PaperCraft Release"
gh variable set REQUIRE_SIGNED_RELEASE_TAGS --body "true"
gh variable set REQUIRE_SIGNED_RELEASE_COMMITS --body "true"
```

### Local Git Signing Setup (Windows PowerShell — SSH)

```powershell
# 1. Generate a dedicated Ed25519 signing key once. No passphrase keeps
#    automated commits/tags non-interactive; restrict the file permissions
#    and rotate the key if it is ever exposed.
ssh-keygen -t ed25519 -C "your-verified-github-email@example.com" -f "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing" -N ""

# 2. Print the public key and add it on GitHub:
#    Settings -> SSH and GPG keys -> New SSH key -> Key type: Signing Key
Get-Content "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing.pub"

# 3. Configure this clone (add --global to sign every repository):
git config gpg.format ssh
git config user.signingkey "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing.pub"
git config commit.gpgsign true
git config tag.gpgsign true
$pub = (Get-Content "$env:USERPROFILE\.ssh\id_ed25519_papercraft_signing.pub" -Raw).Trim()
Set-Content "$env:USERPROFILE\.ssh\allowed_signers" ('your-verified-github-email@example.com namespaces="git" ' + $pub) -NoNewline
git config gpg.ssh.allowedSignersFile "$env:USERPROFILE\.ssh\allowed_signers"

# 4. Daily usage (auto-signing is on; explicit flags also work):
git commit -S -m "feat: ..."
git tag -s v0.10.0 -m "PaperCraft v0.10.0"
git push origin v0.10.0

# 5. Verify locally:
git log -1 --format='%G? %GS'
git tag -v v0.10.0
```

### Release Signature Checklist

1. Confirm the public key is registered as a **Signing Key** on GitHub (not only as an authentication key).
2. Create the release commit with signing enabled (`commit.gpgsign=true` or `git commit -S`) or through **Cut Verified Release**.
3. Create the tag with signing enabled (`tag.gpgsign=true` or `git tag -s`). Never push an unsigned `v*` tag.
4. Verify locally with `git verify-commit HEAD` and `git verify-tag vX.Y.Z`.
5. Push the commit and tag, then verify on GitHub:
   ```powershell
   python -B .github/scripts/verify_release_signatures.py --tag vX.Y.Z --repo Alyx-Labs/papercraft --require-verified
   ```
6. If an existing release tag is unsigned but its commit must stay unchanged, re-sign only the tag object (`git tag -s -f vX.Y.Z -m "PaperCraft vX.Y.Z" <commit>` and force-push the tag). The commit badge remains absent until the commit itself is rewritten.
7. Never delete or overwrite published release assets to fix a badge; cut a new patch release if the artifacts themselves need changes.

---

## 5. Pre-Release Technical Checklist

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
   cargo xtask release-check --strict
   ```
   *(Runs `cargo xtask ci`, `wasm32` `check`/`clippy`, `.github/scripts` unit tests, `prepare_release.py --check`, strict Android metadata validation, and `cargo deny check`.)*
4. **Merge `dev` -> `main`, tag `vX.Y.Z`, and publish release notes** structured under `**Features**`, `**Improvements**`, and `**Bug Fixes**` (kept under Discord's 2000 UTF-16 character limit).

---

## 6. Maintainer Release Command Templates

Per [`AGENTS.md`](../AGENTS.md), releasing or pushing to `main` / `v*` requires explicit confirmation of the **channel**, **target version/bump**, and **git execution permission**. Use any of these templates directly in chat to specify everything in a single request:

- **Public production release — PATCH** *(e.g. bug fixes: `0.10.0 -> 0.10.1`)*:
  > Publish a public PATCH release: verify CI (`cargo xtask ci` and wasm32), bump version and Android metadata, commit on `dev`, fast-forward and push `main`, draft release notes, create and push the clean `vX.Y.Z` tag.
- **Public production release — MINOR** *(e.g. features / Beta milestone: `0.10.0 -> 0.11.0`)*:
  > Publish a public MINOR release (`0.10.0`): verify CI (`cargo xtask ci` and wasm32), sync version (`Cargo.toml`, `README.md`, `version.properties`, changelogs), commit on `dev`, fast-forward and push `main`, draft release notes, create and push `v0.10.0`.
- **Public production release — MAJOR** *(e.g. stable milestone: `1.0.0`)*:
  > Publish a public MAJOR release (`1.0.0`): verify CI (`cargo xtask ci` and wasm32), sync version and metadata, commit on `dev`, fast-forward and push `main`, draft release notes, create and push `v1.0.0`.
- **Web deploy only (manual `pages.yml` on `main` — updates `web.papercraft.ink`):**
  > Deploy Web only (without creating a tag or public release): verify CI, commit/push `main` if needed, and manually trigger `gh workflow run pages.yml --ref main`.
- **Preview Pre-release (`vX.Y.Z-rc.1` — no stable updater/Discord/store triggers):**
  > Publish pre-release `v0.10.0-rc.1`: verify CI, sync version as `0.10.0-rc.1`, create the pre-release tag and GitHub Pre-release without updating stable `latest.json` or F-Droid feeds.

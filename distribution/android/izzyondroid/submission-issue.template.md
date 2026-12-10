# IzzyOnDroid Inclusion Request Template

Submit a new issue at: https://codeberg.org/IzzyOnDroid/repodata/issues

---

## Application Details

- **App Name:** PaperCraft
- **Application ID:** `ink.papercraft.app`
- **Version Name / Code:** `0.10.0` / `100099`
- **Release Tag:** `v0.10.0`
- **Release Commit:** `772e5db2f0adfa2af122518008d70a124ceb26ed`
- **Source Repository:** https://github.com/Alyx-Labs/papercraft
- **Contact:** contact@papercraft.ink
- **Privacy Policy:** https://www.papercraft.ink/privacy/
- **Release Page:** https://github.com/Alyx-Labs/papercraft/releases/tag/v0.10.0
- **ARM64 APK:** https://github.com/Alyx-Labs/papercraft/releases/download/v0.10.0/papercraft-0.10.0-android-arm64-v8a.apk
- **Release Feed / Binary URL Pattern:** https://github.com/Alyx-Labs/papercraft/releases/download/v%v/papercraft-%v-android-arm64-v8a.apk
- **Signing Certificate SHA-256:** `2c9efb07b26179fb14a6e94a25bac8238a05d2e5f49b5482f5e3ee239989bfdd`
- **License:** `MIT OR Apache-2.0` (source code); official PaperCraft brand assets are permitted for unmodified official builds per `apps/papercraft/assets/branding/LICENSE-brand.txt`
- **Categories:** Writing, Graphics

## Reviewer Notes

PaperCraft is open-source software. The source code is dual-licensed under `MIT OR Apache-2.0`. Only the visual brand assets, names, wordmarks, and trademarks are governed separately by `apps/papercraft/assets/branding/LICENSE-brand.txt`; that license explicitly permits unmodified official PaperCraft builds to retain the supplied branding.

The app contains no ads, analytics, trackers, proprietary cloud dependencies, or in-app APK self-updater. Network access is optional and used only for a user-configured self-hosted sync server. The ARM64 release APK is signed with the permanent developer key identified above.

**APK size exception request:** The ABI-specific ARM64 APK is 40.98 MiB because it includes the native pure-Rust handwriting, rendering, and PDF engine. I kindly request an exception to the usual 30 MB guideline. This is a single-ABI package, not a larger universal APK.

## Pre-Submission Checklist

- [x] Signed release APK published on GitHub Releases (never overwritten/replaced after upload)
- [x] `fastlane/metadata/android/en-US/` committed and included in the tagged release (`title.txt`, `short_description.txt`, `full_description.txt`, `images/icon.png`, `images/featureGraphic.png`, and at least 2 screenshots)
- [x] No proprietary Google Play dependencies (`dependenciesInfo.includeInApk = false`, verified with `android_release.py inspect-apk`)
- [x] No trackers, ads, analytics, or non-free binary blobs
- [x] No in-app APK self-updater (updates are distributed cleanly via GitHub Releases / store repositories)
- [x] Reproducible build option documented in [`distribution/android/fdroid/ink.papercraft.app.yml`](https://github.com/Alyx-Labs/papercraft/blob/main/distribution/android/fdroid/ink.papercraft.app.yml)

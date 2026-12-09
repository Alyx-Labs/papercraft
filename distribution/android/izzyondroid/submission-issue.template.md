# IzzyOnDroid Inclusion Request Template

Submit a new issue at: https://codeberg.org/IzzyOnDroid/repodata/issues

---

## Application Details

- **App Name:** PaperCraft
- **Application ID:** `ink.papercraft.app`
- **Source Repository:** https://github.com/Alyx-Labs/papercraft
- **Contact:** contact@papercraft.ink
- **Privacy Policy:** https://web.papercraft.ink/privacy/
- **Release Feed / Binary URL:** https://github.com/Alyx-Labs/papercraft/releases/download/v%v/papercraft-%v-android-arm64-v8a.apk
- **First Signed Release Tag:** `REPLACE_WITH_TAG` (e.g., `v0.10.0`)
- **Signing Certificate SHA-256:** `2c9efb07b26179fb14a6e94a25bac8238a05d2e5f49b5482f5e3ee239989bfdd`
- **License:** `MIT OR Apache-2.0` (source code); official PaperCraft brand assets are permitted for unmodified official builds per `apps/papercraft/assets/branding/LICENSE-brand.txt`
- **Categories:** Writing, Graphics

## Pre-Submission Checklist

- [ ] Signed release APK published on GitHub Releases (never overwritten/replaced after upload)
- [ ] `fastlane/metadata/android/en-US/` committed and included in the tagged release (`title.txt`, `short_description.txt`, `full_description.txt`, `images/icon.png`, `images/featureGraphic.png`, and at least 2 screenshots)
- [ ] No proprietary Google Play dependencies (`dependenciesInfo.includeInApk = false`, verified with `android_release.py inspect-apk`)
- [ ] No trackers, ads, analytics, or non-free binary blobs
- [ ] No in-app APK self-updater (updates are distributed cleanly via GitHub Releases / store repositories)
- [ ] Reproducible build option documented in [`distribution/android/fdroid/ink.papercraft.app.yml`](https://github.com/Alyx-Labs/papercraft/blob/main/distribution/android/fdroid/ink.papercraft.app.yml)

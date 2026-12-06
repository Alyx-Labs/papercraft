# PaperCraft Android Store Metadata (`fastlane/`)

This directory provides a single source of truth consumed by **F-Droid**, **IzzyOnDroid**, and (when enabled) **Google Play Store** and **Samsung Galaxy Store**.

## Directory Layout

```text
fastlane/
├── Appfile
├── Fastfile
├── Gemfile.example
├── Pluginfile.example
└── metadata/
    └── android/
        └── en-US/
            ├── title.txt                  (<= 30 chars)
            ├── short_description.txt      (<= 80 chars)
            ├── full_description.txt       (<= 4000 chars)
            ├── changelogs/
            │   ├── default.txt            (<= 500 chars fallback)
            │   └── <versionCode>.txt      (<= 500 chars per release)
            └── images/
                ├── icon.png               (512x512 PNG)
                ├── featureGraphic.png     (1024x500 PNG/JPG - add before store listing)
                ├── phoneScreenshots/      (min 2 images, e.g. 01_canvas.png, 02_library.png)
                ├── sevenInchScreenshots/  (min 2 images for 7" tablets, optional)
                └── tenInchScreenshots/    (min 2 images for 10" tablets, recommended)
```

## Store Rules & Notes

- **App Title (`title.txt`)**: Maximum `30` characters.
- **Short Description (`short_description.txt`)**: Maximum `80` characters.
- **Full Description (`full_description.txt`)**: Maximum `4000` characters. Avoid referencing third-party note-taking apps.
- **Changelogs (`changelogs/<versionCode>.txt`)**: Maximum `500` characters per file. File stem must match the integer `versionCode` computed from `Cargo.toml` (for example `90699.txt` for `0.9.6`). Run `python .github/scripts/android_release.py version-info` to verify the code for any version.
- **App Icon (`images/icon.png`)**: `512x512` PNG copied unmodified from `apps/papercraft/assets/branding/papercraft-512.png` per `apps/papercraft/assets/branding/LICENSE-brand.txt`. Note that the generated branding PNG uses 8-bit indexed color (`color_type=3`): F-Droid and IzzyOnDroid accept it directly, while Google Play requires a 32-bit RGBA (`color_type=6`) `512x512` PNG uploaded in Play Console (or placed at `icon.png` if you regenerate a 32-bit RGBA PNG without altering the artwork).
- **Feature Graphic (`images/featureGraphic.png`)**: `1024x500` PNG or JPEG (no alpha required). Required by Google Play and strongly recommended for F-Droid/Galaxy Store.
- **Screenshots**: Place at least 2 screenshots inside `phoneScreenshots/` and (recommended for a handwriting/tablet app) `tenInchScreenshots/`. Name them sequentially (`01_workspace.png`, `02_library.png`, ...). Do not place `.txt` notes inside `images/`.
- **Video (`video.txt`)**: Intentionally omitted until a live store promo video URL exists.
- **Additional Locales**: Duplicate `en-US/` to another BCP-47 locale folder (such as `pt-BR/` or `es-ES/`), translate the `.txt` files, and validate with:
  ```bash
  python .github/scripts/android_release.py validate-metadata
  ```

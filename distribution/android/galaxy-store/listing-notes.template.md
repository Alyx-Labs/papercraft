# Samsung Galaxy Store Listing Notes (`ink.papercraft.app`)

Use this checklist when setting up PaperCraft in the **Samsung Galaxy Store Seller Portal**.

## Required Portal Assets

- **App Title:** `PaperCraft` (`fastlane/metadata/android/en-US/title.txt`)
- **Short & Full Descriptions:** `fastlane/metadata/android/en-US/short_description.txt` and `full_description.txt`
- **App Icon:** `512x512` PNG (`fastlane/metadata/android/en-US/images/icon.png`)
- **Cover Image / Feature Graphic:** `1024x500` PNG/JPG (`fastlane/metadata/android/en-US/images/featureGraphic.png`)
- **Screenshots:** At least 4 screenshots recommended (`phoneScreenshots/` and especially `tenInchScreenshots/` for Galaxy Tab / S Pen showcase)
- **Privacy Policy URL:** `https://papercraft.ink/privacy` *(REPLACE_WITH_HOSTED_PRIVACY_POLICY_URL)*
- **Google Mobile Services (`gms`):** `N` (PaperCraft is pure Rust with zero GMS dependencies)

## Highlighted Device Compatibility Notes

- **S Pen & Hardware Stylus:** Supports pressure sensitivity, tilt, orientation, barrel buttons, inverted eraser end, and unbuffered stylus motion dispatch (`requestUnbufferedDispatch`).
- **Galaxy Tab & Large Screens:** Supports split/landscape resizeable windows (`android:resizeableActivity="true"`) and external file associations (`.pcraft`, `.pcraftpkg`, `.pdf`).

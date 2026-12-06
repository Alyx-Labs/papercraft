#!/usr/bin/env python3
"""Android release versioning, metadata validation, APK inspection, and manifest generator."""

from __future__ import annotations

import argparse
import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import struct
import sys
from typing import Any
import zipfile

sys.dont_write_bytecode = True

DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]
APPLICATION_ID = "ink.papercraft.app"
MIN_SDK = 26
TARGET_SDK = 35
MAX_APK_SCAN_BYTES = 512 * 1024 * 1024

MAX_TITLE_CHARS = 30
MAX_SHORT_DESC_CHARS = 80
MAX_FULL_DESC_CHARS = 4000
MAX_CHANGELOG_CHARS = 500

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
APK_SIG_BLOCK_MAGIC = b"APK Sig Block 42"
APK_V2_SCHEME_ID = 0x7109871A
APK_V3_SCHEME_ID = 0xF05368C0
APK_V3_1_SCHEME_ID = 0x1B93AD61
PLAY_DEPENDENCY_METADATA_ID = 0x504B4453
KNOWN_SIGNING_BLOCK_IDS = {
    APK_V2_SCHEME_ID,
    APK_V3_SCHEME_ID,
    APK_V3_1_SCHEME_ID,
    PLAY_DEPENDENCY_METADATA_ID,
    0x42726577,  # SourceStamp v1
    0x6DFF800D,  # SourceStamp v2
}
SCREENSHOT_DIRS = (
    "phoneScreenshots",
    "sevenInchScreenshots",
    "tenInchScreenshots",
    "tvScreenshots",
    "wearScreenshots",
)
IMAGE_EXTENSIONS = {".png", ".jpg", ".jpeg", ".webp"}
SUPPORTED_ABIS = ("arm64-v8a", "armeabi-v7a", "x86_64", "x86", "universal")

PRERELEASE_RE = re.compile(
    r"^(alpha|beta|rc)(?:[.-]?(\d+))?(?:$|[.-].*)",
    re.IGNORECASE,
)
VERSION_LINE_RE = re.compile(r'^\s*version\s*=\s*"([^"]+)"')
SEMVER_PART_RE = re.compile(r"^\d+$")
SEMVER_IDENT_RE = re.compile(r"^[0-9A-Za-z-]+$")


def _load_discord_release() -> Any | None:
    script_path = Path(__file__).with_name("discord_release.py")
    if not script_path.is_file():
        return None
    spec = importlib.util.spec_from_file_location("discord_release", script_path)
    if spec is None or spec.loader is None:
        return None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def read_workspace_version(cargo_toml: Path) -> str:
    """Read `version` from `[workspace.package]` in Cargo.toml."""
    if not cargo_toml.is_file():
        raise FileNotFoundError(f"Cargo.toml not found at {cargo_toml}")
    in_workspace_pkg = False
    for raw_line in cargo_toml.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if line.startswith("["):
            in_workspace_pkg = line == "[workspace.package]"
            continue
        if in_workspace_pkg:
            match = VERSION_LINE_RE.match(line)
            if match:
                return match.group(1)
    raise ValueError(f"Could not find [workspace.package] version in {cargo_toml}")


def _validate_single_line_version(version: str) -> str:
    if not version or any(ord(ch) < 0x20 or ord(ch) == 0x7F or ch.isspace() for ch in version):
        raise ValueError(f"Version contains invalid whitespace or control characters: {version!r}")
    return version


def _validate_semver_segments(raw: str, label: str) -> None:
    if not raw or any(not SEMVER_IDENT_RE.fullmatch(seg) for seg in raw.split(".")):
        raise ValueError(f"Invalid SemVer {label} metadata: {raw!r}")


def normalize_version(version_or_tag: str) -> str:
    clean = version_or_tag.strip()
    if clean.startswith(("v", "V")):
        clean = clean[1:]
    return _validate_single_line_version(clean)


def is_prerelease(version_or_tag: str) -> bool:
    clean = normalize_version(version_or_tag).split("+", 1)[0]
    return "-" in clean


def version_code_from_semver(version_or_tag: str) -> int:
    """Convert SemVer (`major.minor.patch[-pre]`) into a monotonic Android versionCode."""
    normalized = normalize_version(version_or_tag)
    if "+" in normalized:
        clean, build_meta = normalized.split("+", 1)
        _validate_semver_segments(build_meta, "build")
    else:
        clean = normalized
    if "-" in clean:
        core, prerelease = clean.split("-", 1)
        _validate_semver_segments(prerelease, "prerelease")
    else:
        core, prerelease = clean, ""

    parts = core.split(".")
    if len(parts) != 3 or not all(SEMVER_PART_RE.fullmatch(p) for p in parts):
        raise ValueError(
            f"Expected SemVer major.minor.patch for Android versionCode, got {version_or_tag!r}"
        )
    major, minor, patch = (int(p) for p in parts)
    if not (0 <= major <= 2000 and 0 <= minor <= 99 and 0 <= patch <= 99):
        raise ValueError(
            f"Version components out of Android versionCode bounds (major 0..2000, minor/patch 0..99): {version_or_tag!r}"
        )

    if not prerelease:
        pre_offset = 99
    else:
        match = PRERELEASE_RE.match(prerelease)
        if not match:
            pre_offset = 0
        else:
            label = match.group(1).lower()
            num = int(match.group(2)) if match.group(2) else 0
            if label == "rc":
                pre_offset = 80 + min(max(num, 0), 18)
            elif label == "beta":
                pre_offset = 40 + min(max(num, 0), 39)
            elif label == "alpha":
                pre_offset = 1 + min(max(num, 0), 38)
            else:
                pre_offset = 0

    return (major * 1_000_000) + (minor * 10_000) + (patch * 100) + pre_offset


def read_png_info(path: Path) -> tuple[int, int, int, int]:
    """Return `(width, height, bit_depth, color_type)` from a PNG header."""
    with path.open("rb") as fh:
        header = fh.read(33)
    if len(header) < 26 or header[:8] != PNG_SIGNATURE:
        raise ValueError(f"{path} is not a valid PNG file")
    ihdr_len = struct.unpack_from(">I", header, 8)[0]
    ihdr_type = header[12:16]
    if ihdr_len != 13 or ihdr_type != b"IHDR":
        raise ValueError(f"{path} has an invalid PNG IHDR chunk")
    width, height, bit_depth, color_type = struct.unpack_from(">IIBB", header, 16)
    return width, height, bit_depth, color_type


def read_apk_signing_blocks(path: Path) -> dict[str, Any]:
    """Parse Android APK Signing Block IDs from a ZIP/APK container."""
    file_size = path.stat().st_size
    if file_size > MAX_APK_SCAN_BYTES:
        raise ValueError(f"APK size {file_size} exceeds scan limit")

    with path.open("rb") as fh:
        tail_size = min(file_size, 65_557)
        fh.seek(file_size - tail_size)
        tail = fh.read(tail_size)

        eocd_pos = -1
        search_end = len(tail)
        while True:
            idx = tail.rfind(b"PK\x05\x06", 0, search_end)
            if idx < 0:
                break
            if idx + 22 <= len(tail):
                comment_len = struct.unpack_from("<H", tail, idx + 20)[0]
                if idx + 22 + comment_len == len(tail):
                    eocd_pos = idx
                    break
            search_end = idx

        if eocd_pos < 0:
            raise ValueError(f"{path} is missing a ZIP End of Central Directory record")

        cd_offset = struct.unpack_from("<I", tail, eocd_pos + 16)[0]
        if cd_offset < 32 or cd_offset > file_size:
            return {
                "has_signing_block": False,
                "block_ids": [],
                "has_v2": False,
                "has_v3": False,
                "has_v3_1": False,
                "has_play_dependency_metadata": False,
                "unknown_block_ids": [],
            }

        fh.seek(cd_offset - 24)
        footer = fh.read(24)
        if len(footer) != 24 or footer[8:24] != APK_SIG_BLOCK_MAGIC:
            return {
                "has_signing_block": False,
                "block_ids": [],
                "has_v2": False,
                "has_v3": False,
                "has_v3_1": False,
                "has_play_dependency_metadata": False,
                "unknown_block_ids": [],
            }

        footer_size = struct.unpack_from("<Q", footer, 0)[0]
        block_start = cd_offset - footer_size - 8
        if footer_size < 24 or block_start < 0:
            raise ValueError(f"{path} has a malformed APK Signing Block size")

        fh.seek(block_start)
        header_size_bytes = fh.read(8)
        if len(header_size_bytes) != 8:
            raise ValueError(f"{path} has a truncated APK Signing Block header")
        header_size = struct.unpack_from("<Q", header_size_bytes, 0)[0]
        if header_size != footer_size:
            raise ValueError(
                f"{path} APK Signing Block header/footer size mismatch ({header_size} vs {footer_size})"
            )

        pairs_len = footer_size - 24
        pairs_data = fh.read(pairs_len)
        if len(pairs_data) != pairs_len:
            raise ValueError(f"{path} has truncated APK Signing Block pairs")

    block_ids: list[int] = []
    offset = 0
    while offset + 8 <= len(pairs_data):
        pair_size = struct.unpack_from("<Q", pairs_data, offset)[0]
        offset += 8
        if pair_size < 4 or offset + pair_size > len(pairs_data):
            raise ValueError(f"{path} has an invalid APK Signing Block entry length")
        pair_id = struct.unpack_from("<I", pairs_data, offset)[0]
        block_ids.append(pair_id)
        offset += pair_size

    return {
        "has_signing_block": True,
        "block_ids": [f"0x{bid:08x}" for bid in block_ids],
        "has_v2": APK_V2_SCHEME_ID in block_ids,
        "has_v3": APK_V3_SCHEME_ID in block_ids,
        "has_v3_1": APK_V3_1_SCHEME_ID in block_ids,
        "has_play_dependency_metadata": PLAY_DEPENDENCY_METADATA_ID in block_ids,
        "unknown_block_ids": [
            f"0x{bid:08x}" for bid in block_ids if bid not in KNOWN_SIGNING_BLOCK_IDS
        ],
    }


def inspect_apk(
    path: Path,
    *,
    expected_abis: list[str] | None = None,
    require_v2: bool = False,
) -> dict[str, Any]:
    """Verify APK contents, ABIs, reproducible flags, and APK Signing Block IDs."""
    if not path.is_file():
        raise FileNotFoundError(f"APK not found: {path}")

    with zipfile.ZipFile(path, "r") as zf:
        entries = set(zf.namelist())

    has_manifest = "AndroidManifest.xml" in entries
    has_vcs_info = "META-INF/version-control-info.textproto" in entries
    found_abis = sorted(
        entry.split("/")[1]
        for entry in entries
        if entry.startswith("lib/") and entry.endswith("/libpapercraft_android.so") and entry.count("/") == 2
    )
    signing = read_apk_signing_blocks(path)

    errors: list[str] = []
    warnings: list[str] = []

    if not has_manifest:
        errors.append("APK is missing AndroidManifest.xml.")
    if has_vcs_info:
        errors.append(
            "APK contains META-INF/version-control-info.textproto; ensure buildTypes.release.vcsInfo.include = false."
        )
    if signing["has_play_dependency_metadata"]:
        errors.append(
            "APK contains Google Play dependency metadata signing block (0x504b4453); ensure dependenciesInfo.includeInApk = false."
        )
    for abi in expected_abis or []:
        if abi not in found_abis:
            errors.append(
                f"APK is missing native library lib/{abi}/libpapercraft_android.so (found ABIs: {found_abis})."
            )
    if require_v2 and not (signing["has_v2"] or signing["has_v3"]):
        errors.append(
            "APK does not contain an APK Signature Scheme v2/v3 signing block."
        )
    if signing["unknown_block_ids"]:
        warnings.append(
            f"APK contains unrecognized signing block IDs: {', '.join(signing['unknown_block_ids'])}"
        )

    return {
        "path": str(path),
        "size_bytes": path.stat().st_size,
        "has_manifest": has_manifest,
        "has_vcs_info": has_vcs_info,
        "found_abis": found_abis,
        "signing": signing,
        "errors": errors,
        "warnings": warnings,
    }


def _read_version_properties(path: Path) -> tuple[str | None, int | None]:
    if not path.is_file():
        return None, None
    name: str | None = None
    code: int | None = None
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        key, val = k.strip(), v.strip()
        if key == "VERSION_NAME":
            name = val
        elif key == "VERSION_CODE" and val.isdigit():
            code = int(val)
    return name, code


def _validate_obtainium_config(
    config_path: Path, errors: list[str]
) -> None:
    if not config_path.is_file():
        errors.append(f"Missing Obtainium template: {config_path}")
        return
    try:
        data = json.loads(config_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        errors.append(f"Invalid JSON in {config_path}: {exc}")
        return
    apps = data.get("apps")
    if not isinstance(apps, list) or not apps:
        errors.append(f"{config_path} must contain a non-empty `apps` array.")
        return
    for idx, entry in enumerate(apps):
        if not isinstance(entry, dict):
            errors.append(f"{config_path} apps[{idx}] must be an object.")
            continue
        for field in ("id", "url", "name", "author"):
            if not isinstance(entry.get(field), str) or not entry[field].strip():
                errors.append(f"{config_path} apps[{idx}] is missing `{field}`.")
        raw_settings = entry.get("additionalSettings")
        if not isinstance(raw_settings, str):
            errors.append(
                f"{config_path} apps[{idx}].additionalSettings must be a JSON-encoded string."
            )
            continue
        try:
            parsed_settings = json.loads(raw_settings)
        except json.JSONDecodeError as exc:
            errors.append(
                f"{config_path} apps[{idx}].additionalSettings is invalid JSON: {exc}"
            )
            continue
        if not isinstance(parsed_settings, dict):
            errors.append(
                f"{config_path} apps[{idx}].additionalSettings must decode to an object."
            )
            continue
        regex = parsed_settings.get("apkFilterRegEx")
        if regex is not None:
            if not isinstance(regex, str):
                errors.append(
                    f"{config_path} apps[{idx}].additionalSettings.apkFilterRegEx must be a string."
                )
            else:
                try:
                    re.compile(regex)
                except re.error as exc:
                    errors.append(
                        f"{config_path} apps[{idx}] invalid apkFilterRegEx {regex!r}: {exc}"
                    )


def _validate_locale_dir(
    locale_dir: Path,
    *,
    is_default_locale: bool,
    strict: bool,
    errors: list[str],
    warnings: list[str],
) -> None:
    loc = locale_dir.name
    text_rules = (
        ("title.txt", MAX_TITLE_CHARS, is_default_locale),
        ("short_description.txt", MAX_SHORT_DESC_CHARS, is_default_locale),
        ("full_description.txt", MAX_FULL_DESC_CHARS, is_default_locale),
    )
    for fname, limit, required in text_rules:
        fpath = locale_dir / fname
        if not fpath.is_file():
            if required:
                errors.append(f"Missing required metadata file: {fpath}")
            continue
        text = fpath.read_text(encoding="utf-8").strip()
        if not text:
            errors.append(f"Metadata file is empty: {fpath}")
        elif len(text) > limit:
            errors.append(
                f"{loc}/{fname} exceeds {limit} characters ({len(text)} chars)."
            )

    changelogs_dir = locale_dir / "changelogs"
    if changelogs_dir.is_dir():
        for cpath in sorted(changelogs_dir.iterdir()):
            if not cpath.is_file() or cpath.name == ".gitkeep":
                continue
            if cpath.suffix != ".txt":
                warnings.append(f"Unexpected non-.txt changelog file: {cpath}")
                continue
            stem = cpath.stem
            if stem != "default" and not (stem.isdigit() and int(stem) > 0):
                errors.append(
                    f"Invalid changelog filename {cpath.name}; expected default.txt or <versionCode>.txt."
                )
            content = cpath.read_text(encoding="utf-8").strip()
            if not content:
                errors.append(f"Changelog file is empty: {cpath}")
            elif len(content) > MAX_CHANGELOG_CHARS:
                errors.append(
                    f"{loc}/changelogs/{cpath.name} exceeds {MAX_CHANGELOG_CHARS} characters ({len(content)} chars)."
                )
    elif is_default_locale:
        warnings.append(f"Missing changelogs directory in {locale_dir}")

    images_dir = locale_dir / "images"
    icon_path = images_dir / "icon.png"
    if icon_path.is_file():
        try:
            w, h, _depth, color_type = read_png_info(icon_path)
            if (w, h) != (512, 512):
                errors.append(
                    f"{loc}/images/icon.png must be 512x512 px (found {w}x{h})."
                )
            elif color_type != 6:
                warnings.append(
                    f"{loc}/images/icon.png uses PNG color_type={color_type} instead of 32-bit RGBA (color_type=6); F-Droid and IzzyOnDroid accept it, while Google Play requires 32-bit RGBA."
                )
        except ValueError as exc:
            errors.append(str(exc))
    elif is_default_locale:
        errors.append(f"Missing required icon: {icon_path}")

    fg_path = images_dir / "featureGraphic.png"
    if fg_path.is_file():
        try:
            w, h, _depth, _ctype = read_png_info(fg_path)
            if (w, h) != (1024, 500):
                errors.append(
                    f"{loc}/images/featureGraphic.png must be 1024x500 px (found {w}x{h})."
                )
        except ValueError as exc:
            errors.append(str(exc))
    elif is_default_locale:
        msg = f"Missing {loc}/images/featureGraphic.png (1024x500 px recommended for F-Droid/Play/Galaxy Store)."
        if strict:
            errors.append(msg)
        else:
            warnings.append(msg)

    screenshot_count = 0
    for sdir_name in SCREENSHOT_DIRS:
        sdir = images_dir / sdir_name
        if not sdir.is_dir():
            continue
        for item in sorted(sdir.iterdir()):
            if item.name == ".gitkeep" or not item.is_file():
                continue
            if item.suffix.lower() not in IMAGE_EXTENSIONS:
                warnings.append(f"Non-image file inside {sdir}: {item.name}")
                continue
            screenshot_count += 1
            if item.suffix.lower() == ".png":
                try:
                    w, h, _depth, _ctype = read_png_info(item)
                    if min(w, h) < 320:
                        errors.append(
                            f"Screenshot {item} is smaller than 320px minimum edge ({w}x{h})."
                        )
                except ValueError as exc:
                    errors.append(str(exc))

    if is_default_locale and screenshot_count < 2:
        msg = f"{loc} has {screenshot_count} screenshot(s); stores require at least 2 screenshots under phoneScreenshots/ or tenInchScreenshots/."
        if strict:
            errors.append(msg)
        else:
            warnings.append(msg)

    if images_dir.is_dir():
        allowed_top = {"icon.png", "featureGraphic.png", ".gitkeep", *SCREENSHOT_DIRS}
        for item in sorted(images_dir.iterdir()):
            if item.name not in allowed_top:
                warnings.append(f"Unexpected entry inside {images_dir}: {item.name}")


def validate_metadata(
    repo_root: Path, *, strict: bool = False
) -> tuple[list[str], list[str]]:
    """Validate Fastlane metadata, version.properties, and Obtainium config."""
    errors: list[str] = []
    warnings: list[str] = []

    cargo_toml = repo_root / "Cargo.toml"
    try:
        ws_version = read_workspace_version(cargo_toml)
        ws_code = version_code_from_semver(ws_version)
    except Exception as exc:  # noqa: BLE001
        errors.append(str(exc))
        ws_version = None
        ws_code = None

    ver_props = repo_root / "apps" / "papercraft-android" / "android" / "version.properties"
    prop_name, prop_code = _read_version_properties(ver_props)
    if prop_name is None or prop_code is None:
        errors.append(f"Missing or incomplete {ver_props}")
    elif ws_version is not None and (prop_name != ws_version or prop_code != ws_code):
        errors.append(
            f"{ver_props} ({prop_name} / {prop_code}) does not match Cargo.toml ({ws_version} / {ws_code}); run `python .github/scripts/android_release.py sync-version`."
        )

    fastlane_root = repo_root / "fastlane" / "metadata" / "android"
    if not fastlane_root.is_dir():
        errors.append(f"Missing Fastlane Android metadata directory: {fastlane_root}")
    else:
        locales = sorted(
            d for d in fastlane_root.iterdir() if d.is_dir() and not d.name.startswith(".")
        )
        en_us = fastlane_root / "en-US"
        if not en_us.is_dir():
            errors.append(f"Missing default en-US locale directory: {en_us}")
        for locale_dir in locales:
            _validate_locale_dir(
                locale_dir,
                is_default_locale=(locale_dir.name == "en-US"),
                strict=strict,
                errors=errors,
                warnings=warnings,
            )

    _validate_obtainium_config(
        repo_root / "distribution" / "android" / "obtainium" / "papercraft.obtainium.json",
        errors,
    )

    return errors, warnings


def format_store_changelog(
    categories: dict[str, list[str]],
    fallback: str,
    max_chars: int = MAX_CHANGELOG_CHARS,
) -> str:
    """Format categorized release items into concise plain text within store limits."""
    order = ("Features", "Improvements", "Bug Fixes")
    items_by_cat = [(cat, categories.get(cat, [])) for cat in order if categories.get(cat)]
    if not items_by_cat:
        text = fallback.strip() or "PaperCraft release."
        if len(text) <= max_chars:
            return text
        return text[: max_chars - 3].rstrip() + "..."

    def _render(chosen: dict[str, list[str]]) -> str:
        blocks = []
        for cat in order:
            lines = chosen.get(cat)
            if lines:
                blocks.append(f"{cat}:\n" + "\n".join(f"- {item}" for item in lines))
        return "\n\n".join(blocks)

    selected: dict[str, list[str]] = {}
    max_len = max(len(items) for _, items in items_by_cat)
    for idx in range(max_len):
        for cat, items in items_by_cat:
            if idx >= len(items):
                continue
            trial = {k: list(v) for k, v in selected.items()}
            trial.setdefault(cat, []).append(items[idx])
            rendered = _render(trial)
            if len(rendered) <= max_chars:
                selected = trial

    if selected:
        return _render(selected)

    first_cat, first_items = items_by_cat[0]
    single = f"{first_cat}:\n- {first_items[0]}"
    return single[: max_chars - 3].rstrip() + "..."


def generate_changelog(
    *,
    tag: str,
    repo_root: Path,
    locale: str = "en-US",
    body_file: Path | None = None,
    write_fastlane: bool = False,
    play_whatsnew_dir: Path | None = None,
) -> tuple[int, str]:
    """Resolve and optionally write Fastlane and Google Play What's New changelogs."""
    version_code = version_code_from_semver(tag)
    locale_dir = repo_root / "fastlane" / "metadata" / "android" / locale / "changelogs"
    fastlane_file = locale_dir / f"{version_code}.txt"
    default_file = locale_dir / "default.txt"

    if fastlane_file.is_file() and fastlane_file.read_text(encoding="utf-8").strip():
        text = fastlane_file.read_text(encoding="utf-8").strip()
        if len(text) > MAX_CHANGELOG_CHARS:
            text = text[: MAX_CHANGELOG_CHARS - 3].rstrip() + "..."
    else:
        discord_mod = _load_discord_release()
        categories: dict[str, list[str]] = {}
        if body_file is not None and body_file.is_file() and discord_mod is not None:
            categories = discord_mod.parse_release_notes(
                body_file.read_text(encoding="utf-8")
            )
        if not categories and discord_mod is not None:
            categories = discord_mod.git_commit_categories(tag, repo_dir=repo_root)
        fallback = (
            default_file.read_text(encoding="utf-8").strip()
            if default_file.is_file()
            else f"PaperCraft {tag} release."
        )
        text = format_store_changelog(categories, fallback, MAX_CHANGELOG_CHARS)
        if write_fastlane:
            locale_dir.mkdir(parents=True, exist_ok=True)
            fastlane_file.write_text(text + "\n", encoding="utf-8")

    if play_whatsnew_dir is not None:
        play_whatsnew_dir.mkdir(parents=True, exist_ok=True)
        # r0adkll/upload-google-play expects files named `whatsnew-<LOCALE>` without `.txt`.
        (play_whatsnew_dir / f"whatsnew-{locale}").write_text(
            text + "\n", encoding="utf-8"
        )

    return version_code, text


def _parse_sha256_sums(sums_file: Path) -> dict[str, str]:
    sums: dict[str, str] = {}
    if not sums_file.is_file():
        return sums
    for line in sums_file.read_text(encoding="utf-8").splitlines():
        parts = line.strip().split(maxsplit=1)
        if len(parts) == 2:
            sums[parts[1].strip().lstrip("*")] = parts[0].strip().lower()
    return sums


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        while True:
            chunk = fh.read(65_536)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest().lower()


def _abi_from_apk_name(file_name: str) -> str:
    stem = file_name[:-4] if file_name.endswith(".apk") else file_name
    if stem.endswith("-unsigned"):
        stem = stem[: -len("-unsigned")]
    for abi in SUPPORTED_ABIS:
        if stem.endswith(f"-android-{abi}"):
            return abi
    return "arm64-v8a"


def build_android_manifest(
    *,
    tag: str,
    assets_dir: Path,
    repo: str,
    sums_file: Path | None = None,
    notes_text: str | None = None,
    signing_meta: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Build the `android-latest.json` sidecar release manifest."""
    version = normalize_version(tag)
    version_code = version_code_from_semver(version)
    sums = _parse_sha256_sums(sums_file) if sums_file else {}
    meta = signing_meta or {}

    apks: dict[str, dict[str, Any]] = {}
    for apk_path in sorted(assets_dir.glob("*.apk")):
        fname = apk_path.name
        abi = _abi_from_apk_name(fname)
        digest = sums.get(fname) or _sha256_file(apk_path)
        apk_signed = (
            bool(meta["signed"])
            if "signed" in meta
            else not fname.endswith("-unsigned.apk")
        )
        apks[abi] = {
            "file_name": fname,
            "abi": abi,
            "url": f"https://github.com/{repo}/releases/download/{tag}/{fname}",
            "sha256": digest,
            "size_bytes": apk_path.stat().st_size,
            "signed": apk_signed,
        }

    bundle_entry: dict[str, Any] | None = None
    aab_files = sorted(assets_dir.glob("*.aab"))
    if aab_files:
        aab_path = aab_files[0]
        fname = aab_path.name
        bundle_entry = {
            "file_name": fname,
            "url": f"https://github.com/{repo}/releases/download/{tag}/{fname}",
            "sha256": sums.get(fname) or _sha256_file(aab_path),
            "size_bytes": aab_path.stat().st_size,
        }

    notes = (notes_text or "").strip() or f"PaperCraft {tag} Android release."
    if len(notes) > 4000:
        notes = notes[:3997] + "..."

    manifest: dict[str, Any] = {
        "schema_version": 1,
        "application_id": APPLICATION_ID,
        "version": version,
        "version_code": version_code,
        "tag": tag,
        "is_prerelease": is_prerelease(version),
        "min_sdk": MIN_SDK,
        "target_sdk": TARGET_SDK,
        "release_url": f"https://github.com/{repo}/releases/tag/{tag}",
        "published_at": datetime.datetime.now(datetime.timezone.utc).strftime(
            "%Y-%m-%dT%H:%M:%SZ"
        ),
        "notes": notes,
        "signed": bool(meta.get("signed", any(v["signed"] for v in apks.values()))),
        "signing_cert_sha256": meta.get("signing_cert_sha256"),
        "apks": apks,
    }
    if bundle_entry is not None:
        manifest["bundle"] = bundle_entry
    return manifest


def _cmd_version_info(args: argparse.Namespace) -> int:
    if args.tag:
        version = normalize_version(args.tag)
    elif args.version:
        version = normalize_version(args.version)
    else:
        version = read_workspace_version(Path(args.cargo_toml))
    version_code = version_code_from_semver(version)
    prerelease = is_prerelease(version)
    payload = {
        "application_id": APPLICATION_ID,
        "version": version,
        "version_code": version_code,
        "is_prerelease": prerelease,
    }
    if args.format == "json":
        print(json.dumps(payload, indent=2))
    elif args.format == "github-output":
        if "\n" in version or "\r" in version:
            raise ValueError(f"Refusing to write multiline version to GITHUB_OUTPUT: {version!r}")
        out_path = os.environ.get("GITHUB_OUTPUT")
        lines = [
            f"version={version}\n",
            f"version_code={version_code}\n",
            f"is_prerelease={'true' if prerelease else 'false'}\n",
        ]
        if out_path:
            with Path(out_path).open("a", encoding="utf-8") as fh:
                fh.writelines(lines)
        else:
            sys.stdout.writelines(lines)
    else:
        print(f"version={version} version_code={version_code} prerelease={prerelease}")
    return 0


def _cmd_sync_version(args: argparse.Namespace) -> int:
    version = read_workspace_version(Path(args.cargo_toml))
    code = version_code_from_semver(version)
    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(
        "# Synchronized from Cargo.toml via: python .github/scripts/android_release.py sync-version\n"
        f"VERSION_NAME={version}\n"
        f"VERSION_CODE={code}\n",
        encoding="utf-8",
    )
    print(f"Synced {out} -> VERSION_NAME={version}, VERSION_CODE={code}")
    return 0


def _cmd_validate_metadata(args: argparse.Namespace) -> int:
    errors, warnings = validate_metadata(Path(args.repo_root), strict=args.strict)
    for warn in warnings:
        print(f"WARNING: {warn}", file=sys.stderr)
    for err in errors:
        print(f"ERROR: {err}", file=sys.stderr)
    if errors:
        return 1
    print(
        f"Android store metadata valid ({len(warnings)} warning(s), 0 errors)."
    )
    return 0


def _cmd_inspect_apk(args: argparse.Namespace) -> int:
    report = inspect_apk(
        Path(args.apk),
        expected_abis=args.abi or [],
        require_v2=args.require_v2,
    )
    if args.format == "json":
        print(json.dumps(report, indent=2))
    else:
        print(
            f"APK {report['path']} ({report['size_bytes']} bytes) ABIs={report['found_abis']} "
            f"signing={report['signing']['block_ids']}"
        )
        for warn in report["warnings"]:
            print(f"WARNING: {warn}", file=sys.stderr)
        for err in report["errors"]:
            print(f"ERROR: {err}", file=sys.stderr)
    return 1 if report["errors"] else 0


def _cmd_generate_changelog(args: argparse.Namespace) -> int:
    code, text = generate_changelog(
        tag=args.tag,
        repo_root=Path(args.repo_root),
        locale=args.locale,
        body_file=Path(args.body_file) if args.body_file else None,
        write_fastlane=args.fastlane_out,
        play_whatsnew_dir=Path(args.play_whatsnew_dir) if args.play_whatsnew_dir else None,
    )
    print(f"Changelog for {args.tag} (versionCode={code}, {len(text)} chars):\n{text}")
    return 0


def _cmd_generate_manifest(args: argparse.Namespace) -> int:
    signing_meta: dict[str, Any] | None = None
    if args.signing_meta and Path(args.signing_meta).is_file():
        signing_meta = json.loads(Path(args.signing_meta).read_text(encoding="utf-8"))

    notes_text: str | None = None
    if args.notes_file and Path(args.notes_file).is_file():
        candidate = Path(args.notes_file).read_text(encoding="utf-8").strip()
        if candidate:
            notes_text = candidate
    if not notes_text:
        discord_mod = _load_discord_release()
        if discord_mod is not None:
            cats = discord_mod.git_commit_categories(args.tag, repo_dir=DEFAULT_REPO_ROOT)
            if cats:
                parts = []
                for cat in discord_mod.CATEGORY_ORDER:
                    if cats.get(cat):
                        parts.append(
                            f"{cat}:\n" + "\n".join(f"- {item}" for item in cats[cat])
                        )
                notes_text = "\n\n".join(parts)

    manifest = build_android_manifest(
        tag=args.tag,
        assets_dir=Path(args.assets_dir),
        repo=args.repo,
        sums_file=Path(args.sums_file) if args.sums_file else None,
        notes_text=notes_text,
        signing_meta=signing_meta,
    )
    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} for {args.tag} (versionCode={manifest['version_code']})")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="PaperCraft Android release & store automation helper."
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_ver = sub.add_parser("version-info", help="Compute Android versionName/versionCode.")
    p_ver.add_argument("--cargo-toml", default=str(DEFAULT_REPO_ROOT / "Cargo.toml"))
    p_ver.add_argument("--version", default="")
    p_ver.add_argument("--tag", default="")
    p_ver.add_argument(
        "--format", choices=("text", "json", "github-output"), default="text"
    )
    p_ver.set_defaults(func=_cmd_version_info)

    p_sync = sub.add_parser(
        "sync-version", help="Sync Cargo.toml version to android/version.properties."
    )
    p_sync.add_argument("--cargo-toml", default=str(DEFAULT_REPO_ROOT / "Cargo.toml"))
    p_sync.add_argument(
        "--output",
        default=str(
            DEFAULT_REPO_ROOT
            / "apps"
            / "papercraft-android"
            / "android"
            / "version.properties"
        ),
    )
    p_sync.set_defaults(func=_cmd_sync_version)

    p_val = sub.add_parser(
        "validate-metadata", help="Validate Fastlane, Obtainium, and version metadata."
    )
    p_val.add_argument("--repo-root", default=str(DEFAULT_REPO_ROOT))
    p_val.add_argument("--strict", action="store_true")
    p_val.set_defaults(func=_cmd_validate_metadata)

    p_apk = sub.add_parser(
        "inspect-apk", help="Inspect APK signing blocks, ABIs, and reproducible flags."
    )
    p_apk.add_argument("apk", help="Path to the built APK file.")
    p_apk.add_argument("--abi", action="append", default=[])
    p_apk.add_argument("--require-v2", action="store_true")
    p_apk.add_argument("--format", choices=("text", "json"), default="text")
    p_apk.set_defaults(func=_cmd_inspect_apk)

    p_chg = sub.add_parser(
        "generate-changelog", help="Generate Fastlane / Google Play What's New text."
    )
    p_chg.add_argument("--tag", required=True)
    p_chg.add_argument("--body-file", default="")
    p_chg.add_argument("--repo-root", default=str(DEFAULT_REPO_ROOT))
    p_chg.add_argument("--locale", default="en-US")
    p_chg.add_argument("--fastlane-out", action="store_true")
    p_chg.add_argument("--play-whatsnew-dir", default="")
    p_chg.set_defaults(func=_cmd_generate_changelog)

    p_man = sub.add_parser(
        "generate-manifest", help="Generate android-latest.json sidecar manifest."
    )
    p_man.add_argument("--tag", required=True)
    p_man.add_argument("--assets-dir", required=True)
    p_man.add_argument("--repo", required=True)
    p_man.add_argument("--output", required=True)
    p_man.add_argument("--sums-file", default="")
    p_man.add_argument("--notes-file", default="")
    p_man.add_argument("--signing-meta", default="")
    p_man.set_defaults(func=_cmd_generate_manifest)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())

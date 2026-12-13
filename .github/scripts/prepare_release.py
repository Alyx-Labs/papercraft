#!/usr/bin/env python3
"""Synchronize workspace version files and Android metadata for a PaperCraft release."""

from __future__ import annotations

import argparse
import importlib.util
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import Any

sys.dont_write_bytecode = True

DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]
CORE_SEMVER_RE = re.compile(r"^(?P<core>\d+\.\d+\.\d+)(?:-(?P<pre>[0-9A-Za-z.-]+))?$")
CARGO_VERSION_LINE_RE = re.compile(r'^(\s*version\s*=\s*")([^"]+)(".*)$')
RELEASE_YML_APP_VER_RE = re.compile(r'^(\s*APP_VER=")([0-9]+\.[0-9]+\.[0-9]+)("\s*)$')
README_BADGE_RE = re.compile(
    r'(alt="Release )v\d+\.\d+\.\d+(?:-(?:alpha|beta))?("[^>]*src="https://img\.shields\.io/badge/release-)v\d+\.\d+\.\d+(?:--(?:alpha|beta))?(-[0-9a-fA-F]{6}\?style=flat-square")'
)
README_RELEASES_LINK_RE = re.compile(
    r'(\[GitHub Releases \(`)v\d+\.\d+\.\d+(?:-(?:alpha|beta))?(`\)\]\(https://github\.com/Alyx-Labs/papercraft/releases/latest\))'
)


def _load_sibling(name: str) -> Any:
    path = Path(__file__).with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load {path}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def parse_clean_version(raw_version: str) -> tuple[str, str, bool]:
    """Validate version (e.g. '0.10.0' or '0.10.0-rc.1') and return (version, core, is_pre)."""
    android_mod = _load_sibling("android_release")
    clean = android_mod.normalize_version(raw_version)
    clean_no_build = clean.split("+", 1)[0]
    match = CORE_SEMVER_RE.fullmatch(clean_no_build)
    if match is None:
        raise ValueError(
            f"Expected SemVer major.minor.patch[-pre], got {raw_version!r}"
        )
    android_mod.version_code_from_semver(clean)
    core = match.group("core")
    is_pre = match.group("pre") is not None
    return clean, core, is_pre


def update_cargo_toml(cargo_toml: Path, version: str) -> bool:
    """Update `version` inside `[workspace.package]` only."""
    raw = cargo_toml.read_text(encoding="utf-8")
    newline = "\r\n" if "\r\n" in raw else "\n"
    trailing_nl = raw.endswith(("\n", "\r"))
    lines = raw.splitlines()
    in_ws_pkg = False
    replaced = False
    updated_lines: list[str] = []

    for line in lines:
        stripped = line.strip()
        if stripped.startswith("["):
            in_ws_pkg = stripped == "[workspace.package]"
            updated_lines.append(line)
            continue
        if in_ws_pkg and not replaced:
            m = CARGO_VERSION_LINE_RE.match(line)
            if m:
                updated_lines.append(f"{m.group(1)}{version}{m.group(3)}")
                replaced = True
                continue
        updated_lines.append(line)

    if not replaced:
        raise ValueError(f"Could not locate [workspace.package] version in {cargo_toml}")
    out = newline.join(updated_lines) + (newline if trailing_nl else "")
    if out == raw:
        return False
    cargo_toml.write_text(out, encoding="utf-8")
    return True


def update_release_workflow_fallback(release_yml: Path, core_version: str) -> bool:
    """Update the macOS fallback APP_VER in `.github/workflows/release.yml`."""
    raw = release_yml.read_text(encoding="utf-8")
    newline = "\r\n" if "\r\n" in raw else "\n"
    trailing_nl = raw.endswith(("\n", "\r"))
    lines = raw.splitlines()
    replaced = False
    updated_lines: list[str] = []

    for line in lines:
        if not replaced:
            m = RELEASE_YML_APP_VER_RE.match(line)
            if m:
                updated_lines.append(f"{m.group(1)}{core_version}{m.group(3)}")
                replaced = True
                continue
        updated_lines.append(line)

    if not replaced:
        raise ValueError(f"Could not locate macOS fallback APP_VER in {release_yml}")
    out = newline.join(updated_lines) + (newline if trailing_nl else "")
    if out == raw:
        return False
    release_yml.write_text(out, encoding="utf-8")
    return True


def update_readme_version(readme_path: Path, version: str) -> bool:
    """Update stable release version badge and download link in README.md."""
    discord_mod = _load_sibling("discord_release")
    stage = discord_mod.release_stage_label(f"v{version}").lower()
    display_tag = f"v{version}-{stage}" if stage else f"v{version}"
    badge_tag = f"v{version}--{stage}" if stage else f"v{version}"

    raw = readme_path.read_text(encoding="utf-8")
    updated, badge_count = README_BADGE_RE.subn(
        rf"\g<1>{display_tag}\g<2>{badge_tag}\g<3>", raw
    )
    updated, link_count = README_RELEASES_LINK_RE.subn(
        rf"\g<1>{display_tag}\g<2>", updated
    )
    if badge_count == 0 or link_count == 0:
        raise ValueError(
            f"Could not locate expected README release badge/link in {readme_path}"
        )
    if updated == raw:
        return False
    readme_path.write_text(updated, encoding="utf-8")
    return True


def refresh_cargo_lock(repo_root: Path) -> None:
    """Refresh Cargo.lock workspace package versions via cargo update -w."""
    for extra in (["--offline"], []):
        proc = subprocess.run(
            ["cargo", "update", "-w", *extra],
            cwd=str(repo_root),
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            return
        last_err = proc.stderr.strip() or proc.stdout.strip()
    raise RuntimeError(f"`cargo update -w` failed: {last_err}")


def _collect_unreleased_subjects(repo_root: Path) -> list[str]:
    discord_mod = _load_sibling("discord_release")
    prev = discord_mod.run_git(
        ["describe", "--tags", "--abbrev=0", "--match", "v*", "HEAD"],
        repo_dir=repo_root,
    )
    if prev and prev.strip():
        cmd = [
            "log",
            "--no-merges",
            "--reverse",
            "--pretty=format:%s",
            f"{prev.strip()}..HEAD",
        ]
    else:
        cmd = [
            "log",
            "--no-merges",
            "--reverse",
            "--pretty=format:%s",
            "-n",
            str(discord_mod.MAX_FALLBACK_COMMITS),
            "HEAD",
        ]
    out = discord_mod.run_git(cmd, repo_dir=repo_root)
    if not out:
        return []
    return [line.strip() for line in out.splitlines() if line.strip()]


def write_fastlane_changelog(
    repo_root: Path,
    version: str,
    *,
    force: bool = False,
) -> Path | None:
    """Write Fastlane changelog `<versionCode>.txt` if missing or forced."""
    android_mod = _load_sibling("android_release")
    discord_mod = _load_sibling("discord_release")
    version_code = android_mod.version_code_from_semver(version)
    changelogs_dir = (
        repo_root / "fastlane" / "metadata" / "android" / "en-US" / "changelogs"
    )
    target = changelogs_dir / f"{version_code}.txt"
    if target.is_file() and target.read_text(encoding="utf-8").strip() and not force:
        return None

    subjects = _collect_unreleased_subjects(repo_root)
    categories = discord_mod.commits_to_categories(subjects) if subjects else {}
    default_file = changelogs_dir / "default.txt"
    fallback = (
        default_file.read_text(encoding="utf-8").strip()
        if default_file.is_file()
        else f"PaperCraft v{version} release."
    )
    text = android_mod.format_store_changelog(
        categories, fallback, android_mod.MAX_CHANGELOG_CHARS
    )
    changelogs_dir.mkdir(parents=True, exist_ok=True)
    target.write_text(text + "\n", encoding="utf-8")
    return target


def prepare_release(
    *,
    repo_root: Path,
    raw_version: str,
    skip_cargo_lock: bool = False,
    update_readme: bool | None = None,
    write_changelog: bool = False,
    force_changelog: bool = False,
) -> dict[str, Any]:
    """Update workspace version files cleanly for the requested release version."""
    android_mod = _load_sibling("android_release")
    version, core_version, is_pre = parse_clean_version(raw_version)
    version_code = android_mod.version_code_from_semver(version)
    tag = f"v{version}"

    update_cargo_toml(repo_root / "Cargo.toml", version)
    if not skip_cargo_lock:
        refresh_cargo_lock(repo_root)

    release_yml = repo_root / ".github" / "workflows" / "release.yml"
    if release_yml.is_file():
        update_release_workflow_fallback(release_yml, core_version)

    should_update_readme = (not is_pre) if update_readme is None else update_readme
    readme = repo_root / "README.md"
    if should_update_readme and readme.is_file():
        update_readme_version(readme, core_version)

    ver_props = (
        repo_root
        / "apps"
        / "papercraft-android"
        / "android"
        / "version.properties"
    )
    ver_props.parent.mkdir(parents=True, exist_ok=True)
    ver_props.write_text(
        "# Synchronized from Cargo.toml via: python .github/scripts/android_release.py sync-version\n"
        f"VERSION_NAME={version}\n"
        f"VERSION_CODE={version_code}\n",
        encoding="utf-8",
    )

    if write_changelog:
        write_fastlane_changelog(repo_root, version, force=force_changelog)

    return {
        "tag": tag,
        "version": version,
        "core_version": core_version,
        "version_code": version_code,
        "is_prerelease": is_pre,
    }


def _write_github_output(meta: dict[str, Any]) -> None:
    out_path = os.environ.get("GITHUB_OUTPUT", "")
    if not out_path:
        return
    lines = [
        f"tag={meta['tag']}\n",
        f"version={meta['version']}\n",
        f"core_version={meta['core_version']}\n",
        f"version_code={meta['version_code']}\n",
        f"is_prerelease={'true' if meta['is_prerelease'] else 'false'}\n",
    ]
    for line in lines:
        if line.count("\n") != 1 or "\r" in line:
            raise ValueError("Invalid multiline value in GITHUB_OUTPUT.")
    with Path(out_path).open("a", encoding="utf-8") as fh:
        fh.writelines(lines)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Bump and sync PaperCraft release version files."
    )
    parser.add_argument(
        "--version",
        required=True,
        help="Target SemVer version (e.g. 0.10.0 or 0.10.0-rc.3).",
    )
    parser.add_argument(
        "--repo-root",
        default=str(DEFAULT_REPO_ROOT),
        help="Path to repository root.",
    )
    parser.add_argument(
        "--skip-cargo-lock",
        action="store_true",
        help="Skip refreshing Cargo.lock via cargo update -w.",
    )
    parser.add_argument(
        "--write-fastlane-changelog",
        action="store_true",
        help="Generate fastlane en-US changelog for this versionCode if missing.",
    )
    parser.add_argument(
        "--force-changelog",
        action="store_true",
        help="Overwrite an existing fastlane changelog for this versionCode.",
    )
    parser.add_argument(
        "--format",
        choices=("text", "github-output"),
        default="text",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        meta = prepare_release(
            repo_root=Path(args.repo_root).resolve(),
            raw_version=args.version,
            skip_cargo_lock=args.skip_cargo_lock,
            write_changelog=args.write_fastlane_changelog,
            force_changelog=args.force_changelog,
        )
        if args.format == "github-output":
            _write_github_output(meta)
        print(
            f"Prepared {meta['tag']} (version={meta['version']}, "
            f"versionCode={meta['version_code']}, prerelease={meta['is_prerelease']})"
        )
        return 0
    except (OSError, ValueError, RuntimeError) as exc:
        print(f"Release preparation failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

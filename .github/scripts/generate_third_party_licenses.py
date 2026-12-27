#!/usr/bin/env python3
"""Generate and verify THIRD-PARTY-LICENSES.md from Cargo.lock, Cargo.toml, and Gradle metadata."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
from typing import Any

sys.dont_write_bytecode = True

DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]
GRADLE_DEP_RE = re.compile(
    r"""^\s*(?:implementation|api|compileOnly|runtimeOnly)\(\s*"([^":]+):([^":]+):([^"]+)"\s*\)""",
    re.MULTILINE,
)
ANDROID_FOSS_GRADLE_DEP_RE = re.compile(
    r"""^\s*(implementation|api|compileOnly|runtimeOnly|fossImplementation|fossApi|fossCompileOnly|fossRuntimeOnly)\(\s*"([^":]+):([^":]+):([^"]+)"\s*\)""",
    re.MULTILINE,
)
NON_FOSS_ANDROID_GRADLE_PREFIXES = (
    "com.google.android.gms",
    "com.google.firebase",
    "com.google.android.play",
    "com.android.billingclient",
    "com.huawei.hms",
    "com.facebook.android",
    "com.appsflyer",
    "io.sentry",
)


@dataclass(frozen=True)
class CrateMetadata:
    name: str
    version: str
    license: str
    authors: tuple[str, ...]
    repository: str
    description: str
    manifest_dir: Path | None


def _cargo_home() -> Path:
    env = os.environ.get("CARGO_HOME", "").strip()
    if env:
        return Path(env)
    return Path.home() / ".cargo"


def _registry_src_dirs(cargo_home: Path | None = None) -> list[Path]:
    base = (cargo_home or _cargo_home()) / "registry" / "src"
    if not base.is_dir():
        return []
    return sorted((p for p in base.iterdir() if p.is_dir()), key=lambda p: p.name)


def parse_cargo_lock(lock_path: Path) -> list[tuple[str, str]]:
    """Return sorted `(name, version)` pairs for all third-party crates in Cargo.lock."""
    data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    out: list[tuple[str, str]] = []
    for pkg in data.get("package", []):
        if isinstance(pkg, dict) and pkg.get("source"):
            name = str(pkg.get("name", "")).strip()
            version = str(pkg.get("version", "")).strip()
            if name and version:
                out.append((name, version))
    return sorted(set(out), key=lambda item: (item[0].lower(), item[0], item[1]))


def collect_direct_dependency_names(repo_root: Path) -> dict[str, set[str]]:
    """Return mapping `crate_name -> set(roles)` for direct dependencies in workspace Cargo.tomls."""
    roles: dict[str, set[str]] = {}

    def record(dep_table: Any, role: str) -> None:
        if not isinstance(dep_table, dict):
            return
        for raw_key, spec in dep_table.items():
            pkg_name = str(raw_key)
            if isinstance(spec, dict):
                if "path" in spec:
                    continue
                if isinstance(spec.get("package"), str) and spec["package"].strip():
                    pkg_name = spec["package"].strip()
            roles.setdefault(pkg_name, set()).add(role)

    ws_toml = repo_root / "Cargo.toml"
    if ws_toml.is_file():
        ws = tomllib.loads(ws_toml.read_text(encoding="utf-8"))
        record(ws.get("workspace", {}).get("dependencies"), "workspace")

    manifest_paths = (
        sorted((repo_root / "crates").glob("*/Cargo.toml"))
        + sorted((repo_root / "apps").glob("*/Cargo.toml"))
        + ([repo_root / "xtask" / "Cargo.toml"] if (repo_root / "xtask" / "Cargo.toml").is_file() else [])
    )
    for manifest in manifest_paths:
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        pkg_name = str(data.get("package", {}).get("name") or manifest.parent.name)
        record(data.get("dependencies"), pkg_name)
        record(data.get("build-dependencies"), f"{pkg_name} (build)")
        for target_tbl in data.get("target", {}).values():
            if isinstance(target_tbl, dict):
                record(target_tbl.get("dependencies"), pkg_name)
                record(target_tbl.get("build-dependencies"), f"{pkg_name} (build)")
    return roles


def _load_meta_from_cargo_toml(
    manifest_path: Path, name: str, version: str
) -> CrateMetadata | None:
    if not manifest_path.is_file():
        return None
    try:
        parsed = tomllib.loads(manifest_path.read_text(encoding="utf-8", errors="replace"))
    except tomllib.TOMLDecodeError:
        return None
    pkg = parsed.get("package")
    if not isinstance(pkg, dict):
        return None
    lic = str(pkg.get("license") or pkg.get("license-file") or "UNSPECIFIED").strip()
    authors_raw = pkg.get("authors") or []
    authors = tuple(str(a).strip() for a in authors_raw if str(a).strip())
    repo = str(pkg.get("repository") or pkg.get("homepage") or "").strip()
    desc = " ".join(str(pkg.get("description") or "").split())
    return CrateMetadata(
        name=name,
        version=version,
        license=lic,
        authors=authors,
        repository=repo,
        description=desc,
        manifest_dir=manifest_path.parent,
    )


def _load_via_cargo_metadata(repo_root: Path) -> dict[tuple[str, str], CrateMetadata]:
    for args in (
        ["cargo", "metadata", "--locked", "--format-version", "1", "--offline"],
        ["cargo", "metadata", "--locked", "--format-version", "1"],
    ):
        try:
            proc = subprocess.run(
                args,
                cwd=str(repo_root),
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                check=False,
                timeout=60,
            )
        except (OSError, subprocess.SubprocessError):
            continue
        if proc.returncode != 0 or not proc.stdout.strip():
            continue
        payload = json.loads(proc.stdout)
        out: dict[tuple[str, str], CrateMetadata] = {}
        for pkg in payload.get("packages", []):
            if not pkg.get("source"):
                continue
            name = str(pkg.get("name", "")).strip()
            ver = str(pkg.get("version", "")).strip()
            lic = str(pkg.get("license") or pkg.get("license_file") or "UNSPECIFIED").strip()
            authors = tuple(str(a).strip() for a in (pkg.get("authors") or []) if str(a).strip())
            repo = str(pkg.get("repository") or pkg.get("homepage") or "").strip()
            desc = " ".join(str(pkg.get("description") or "").split())
            mpath = Path(pkg["manifest_path"]).parent if pkg.get("manifest_path") else None
            out[(name, ver)] = CrateMetadata(
                name=name,
                version=ver,
                license=lic,
                authors=authors,
                repository=repo,
                description=desc,
                manifest_dir=mpath,
            )
        if out:
            return out
    return {}


def resolve_crate_metadata(
    repo_root: Path,
    lock_crates: list[tuple[str, str]],
    *,
    registry_src_dirs: list[Path] | None = None,
    allow_cargo_metadata: bool = True,
) -> dict[tuple[str, str], CrateMetadata]:
    """Resolve Cargo metadata for every `(name, version)` in `Cargo.lock`."""
    reg_dirs = registry_src_dirs if registry_src_dirs is not None else _registry_src_dirs()
    resolved: dict[tuple[str, str], CrateMetadata] = {}
    missing: list[tuple[str, str]] = []

    for name, ver in lock_crates:
        meta = None
        for rdir in reg_dirs:
            cand = rdir / f"{name}-{ver}" / "Cargo.toml"
            meta = _load_meta_from_cargo_toml(cand, name, ver)
            if meta is not None:
                break
        if meta is not None:
            resolved[(name, ver)] = meta
        else:
            missing.append((name, ver))

    if missing and allow_cargo_metadata:
        cm_map = _load_via_cargo_metadata(repo_root)
        for key in missing:
            if key in cm_map:
                resolved[key] = cm_map[key]

    unresolved = [k for k in lock_crates if k not in resolved]
    if unresolved:
        sample = ", ".join(f"{n}@{v}" for n, v in unresolved[:5])
        raise RuntimeError(
            f"Unable to resolve Cargo metadata for {len(unresolved)} crates in Cargo.lock ({sample}). "
            "Run `cargo fetch --locked` first."
        )
    return resolved


def load_allowed_licenses(deny_toml_path: Path) -> set[str]:
    """Read `[licenses].allow` from `deny.toml`."""
    if not deny_toml_path.is_file():
        return set()
    data = tomllib.loads(deny_toml_path.read_text(encoding="utf-8"))
    allow = data.get("licenses", {}).get("allow", [])
    return {str(item).strip() for item in allow if str(item).strip()}


def is_license_expression_allowed(expr: str, allowed: set[str]) -> bool:
    """Evaluate a Cargo SPDX license expression (supports `/`, `OR`, `AND`, `WITH`, parentheses)."""
    if not allowed:
        return True
    cleaned = expr.strip()
    if not cleaned or cleaned == "UNSPECIFIED":
        return False

    # Tokenize parentheses, AND, OR, and license identifiers (preserving `WITH ...`).
    norm = re.sub(r"\s*/\s*", " OR ", cleaned)
    norm = re.sub(r"\s+WITH\s+[0-9A-Za-z.-]+", "", norm)
    tokens: list[str] = []
    i = 0
    while i < len(norm):
        if norm[i].isspace():
            i += 1
            continue
        if norm[i] in "()":
            tokens.append(norm[i])
            i += 1
            continue
        j = i
        while j < len(norm) and not norm[j].isspace() and norm[j] not in "()":
            j += 1
        tokens.append(norm[i:j])
        i = j

    pos = 0

    def parse_or() -> bool:
        nonlocal pos
        val = parse_and()
        while pos < len(tokens) and tokens[pos] == "OR":
            pos += 1
            rhs = parse_and()
            val = val or rhs
        return val

    def parse_and() -> bool:
        nonlocal pos
        val = parse_atom()
        while pos < len(tokens) and tokens[pos] == "AND":
            pos += 1
            rhs = parse_atom()
            val = val and rhs
        return val

    def parse_atom() -> bool:
        nonlocal pos
        if pos >= len(tokens):
            return False
        tok = tokens[pos]
        if tok == "(":
            pos += 1
            val = parse_or()
            if pos < len(tokens) and tokens[pos] == ")":
                pos += 1
            return val
        pos += 1
        return tok in allowed

    result = parse_or()
    return result and pos == len(tokens)


def check_license_compliance(
    resolved: dict[tuple[str, str], CrateMetadata],
    deny_toml_path: Path,
) -> list[str]:
    """Return error descriptions for any crate violating `deny.toml` license allow-list."""
    allowed = load_allowed_licenses(deny_toml_path)
    if not allowed:
        return []
    errors: list[str] = []
    for (name, ver), meta in sorted(resolved.items()):
        if not is_license_expression_allowed(meta.license, allowed):
            errors.append(f"{name} {ver}: license `{meta.license}` is not allowed by deny.toml")
    return errors


def parse_android_gradle_deps(gradle_path: Path) -> list[tuple[str, str, str]]:
    """Extract `(group, artifact, version)` dependencies from `build.gradle.kts`."""
    if not gradle_path.is_file():
        return []
    text = gradle_path.read_text(encoding="utf-8")
    return [(m.group(1), m.group(2), m.group(3)) for m in GRADLE_DEP_RE.finditer(text)]


def check_android_foss_gradle_compliance(gradle_path: Path) -> list[str]:
    """Flag non-FOSS Android SDKs in default or `foss*` Gradle configurations."""
    if not gradle_path.is_file():
        return []
    text = gradle_path.read_text(encoding="utf-8")
    errors: list[str] = []
    for match in ANDROID_FOSS_GRADLE_DEP_RE.finditer(text):
        config, group, artifact, version = match.groups()
        for prefix in NON_FOSS_ANDROID_GRADLE_PREFIXES:
            if group == prefix or group.startswith(f"{prefix}."):
                errors.append(
                    f"Android Gradle `{config}` dependency `{group}:{artifact}:{version}` "
                    f"uses non-FOSS SDK `{prefix}` (not allowed in default/FOSS builds)"
                )
                break
    return errors


def _clean_authors(authors: tuple[str, ...]) -> str:
    if not authors:
        return "Upstream contributors"
    cleaned = [re.sub(r"\s*<[^>]+>", "", a).strip() for a in authors]
    cleaned = [a for a in cleaned if a]
    return ", ".join(cleaned) if cleaned else "Upstream contributors"


def _escape_md_cell(text: str) -> str:
    return text.replace("|", "\\|").replace("\r", " ").replace("\n", " ").strip()


def render_third_party_licenses(
    *,
    repo_root: Path,
    lock_crates: list[tuple[str, str]],
    resolved: dict[tuple[str, str], CrateMetadata],
    direct_roles: dict[str, set[str]],
    gradle_deps: list[tuple[str, str, str]],
) -> str:
    """Render deterministic `THIRD-PARTY-LICENSES.md` from Cargo and repository metadata."""
    lines: list[str] = []
    lines.extend(
        [
            "# Third-Party Licenses & Dependency Inventory",
            "",
            "PaperCraft's original source code and documentation are dual-licensed under **MIT OR Apache-2.0** ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)). Brand names, wordmarks, domains, and official artwork remain proprietary trademarks of Alyx Labs under [LICENSE-brand.txt](apps/papercraft/assets/branding/LICENSE-brand.txt).",
            "",
            "> **Auto-generated Cargo inventory:** Regenerate or verify this file from `Cargo.lock`, `Cargo.toml`, `deny.toml`, and Android Gradle manifests with:",
            "> ```bash",
            "> python -B .github/scripts/generate_third_party_licenses.py",
            "> python -B .github/scripts/generate_third_party_licenses.py --check",
            "> ```",
            "",
            "---",
            "",
        ]
    )

    # 1. Math, LaTeX & Chemistry Stack
    ratex_versions = sorted(
        {ver for (name, ver) in lock_crates if name.startswith("ratex-")}
    )
    ratex_ver_str = ", ".join(f"`{v}`" for v in ratex_versions) if ratex_versions else "`—`"
    ratex_crates = ", ".join(
        f"`{name}`" for (name, _) in lock_crates if name.startswith("ratex-")
    )
    lines.extend(
        [
            "## 1. Math, LaTeX & Chemistry Rendering Stack",
            "",
            "PaperCraft compiles and renders LaTeX math and chemistry expressions 100% locally in pure Rust/WebAssembly (`crates/compose/src/math.rs`), with no external runtime CDN or JavaScript engine:",
            "",
            "| Component | Crates / Origin | Version | Copyright / Authors | License | Source |",
            "|---|---|---|---|---|---|",
            f"| **RaTeX** | {ratex_crates or '`ratex-*`'} | {ratex_ver_str} | RaTeX Contributors | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |",
            "| **KaTeX** *(metrics & layout heritage)* | Ported TeX metrics & symbol tables in `ratex-font` / `ratex-parser` / `ratex-layout` | — | KaTeX Contributors | `MIT` | [katex.org](https://katex.org/) · [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |",
            f"| **KaTeX Fonts** | 20 `KaTeX_*.ttf` font files embedded via `ratex-katex-fonts` (`embed-fonts` feature) | {ratex_ver_str} | KaTeX Contributors | `OFL-1.1` *(SIL Open Font License 1.1)* | [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |",
            "| **mhchem** | Chemistry parser (`\\ce`, `\\pu`, `\\tripledash`) ported from KaTeX `mhchem` 3.3.0 in `ratex-parser` (`mhchem` feature) | `3.3.0` *(port)* | Martin Hensel & KaTeX Contributors | `MIT` | [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |",
            "",
            "### Preserved KaTeX Font Notice (`ratex-katex-fonts/fonts/FONT_NOTICE.txt`)",
            "",
            "> KaTeX font files (`KaTeX_*.ttf`) are taken from the KaTeX project (`https://github.com/KaTeX/KaTeX`) and licensed under the SIL Open Font License, Version 1.1 (`OFL-1.1`). KaTeX's own MIT license applies to its software, not to the font binaries.",
            "",
            "---",
            "",
        ]
    )

    # 2. Bundled Fonts, Icons & Documentation Badges
    lines.extend(
        [
            "## 2. Bundled Fonts, Icons & Documentation Badges",
            "",
            "| Asset | Path / Crate | Author / Copyright Holder | License | Notes |",
            "|---|---|---|---|---|",
            "| **Roboto** (`Regular`, `Medium`, `Bold`, `Italic`, `BoldItalic`) | `crates/compose/assets/fonts/Roboto-*.ttf` | Google / Roboto Authors | `Apache-2.0` | Notice: [`crates/compose/assets/fonts/LICENSE`](crates/compose/assets/fonts/LICENSE) |",
            "| **Bricolage Grotesque** (`Bold`) | `crates/ui-egui/assets/fonts/BricolageGrotesque-Bold.ttf` | Copyright 2022 The Bricolage Grotesque Project Authors | `OFL-1.1` | Notice: [`crates/ui-egui/assets/fonts/OFL.txt`](crates/ui-egui/assets/fonts/OFL.txt) |",
            "| **Lucide Icons** (`lucide-static` v1.72.0) | `crates/ui-egui/assets/icons/lucide/*.svg` | Copyright (c) 2026 Lucide Icons and Contributors | `ISC` | [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE), [`docs/ICONOGRAPHY.md`](docs/ICONOGRAPHY.md) |",
            "| **Feather**-derived icons in Lucide | Listed in `crates/ui-egui/assets/icons/lucide/LICENSE` | Copyright (c) 2013–present Cole Bemis | `MIT` | Included in [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE) |",
            "| **Ubuntu-Light** | Embedded via `epaint_default_fonts` v0.37.0 | Canonical Ltd. / Ubuntu font contributors | `Ubuntu-font-1.0` | Bundled via `egui`/`eframe` `default_fonts` |",
            "| **Hack-Regular** | Embedded via `epaint_default_fonts` v0.37.0 | Copyright 2018 Source Foundry Authors; Bitstream Vera Copyright 2003 Bitstream, Inc.; DejaVu contributors | `MIT` & Bitstream Vera License | Bundled via `egui`/`eframe` `default_fonts` |",
            "| **egui-icons** (subset of `emoji-icon-font`) | Embedded via `epaint_default_fonts` v0.37.0 | Copyright (c) 2014 John Slegers | `MIT` | 5 private-use glyphs bundled unconditionally |",
            "| **NotoEmoji-Regular** (upstream v3.002) | `crates/ui-egui/assets/fonts/NotoEmoji-Variable.ttf` (also embedded via `epaint_default_fonts` v0.37.0) | Copyright 2013 Google LLC / Noto Authors | `OFL-1.1` | Updated Unicode emoji coverage; notice: `crates/ui-egui/assets/fonts/NotoEmoji-OFL.txt` |",
            "| **Noto Color Emoji** (COLRv1 v2.055) | `crates/ui-egui/assets/fonts/NotoColorEmoji-Regular.ttf` | Google / Noto Authors | `OFL-1.1` | Actual color emoji rendering; COLRv1-only repack without the unused OpenType SVG table; notice: `crates/ui-egui/assets/fonts/NotoColorEmoji-OFL.txt` |",
            "| **emoji-icon-font** (complete fallback) | Embedded via `epaint_default_fonts` v0.37.0 (`monochrome_emoji_fonts`) | Copyright (c) 2014 John Slegers | `MIT` | Enabled; notice: `crates/ui-egui/assets/fonts/emoji-icon-font-LICENSE.txt` |",
            "| **Get it on F-Droid** badge *(docs only)* | `distribution/android/fdroid/badge_fdroid.png` | F-Droid Project (`f-droid.org/docs/Badges/`) | `CC-BY-SA-3.0` | Documentation badge only; not compiled into binaries |",
            "| **Get it on Obtainium** badge *(docs only)* | `distribution/android/obtainium/badge_obtainium.png` | Obtainium Project (`github.com/ImranR98/Obtainium`) | Upstream project badge (`GPL-3.0` repo) | Documentation link badge in `README.md` only; not compiled into binaries |",
            "",
            "---",
            "",
        ]
    )

    # 3. Direct Rust / Cargo Dependencies
    lines.extend(
        [
            "## 3. Direct Rust / Cargo Dependencies (`Cargo.toml` & `Cargo.lock`)",
            "",
            "| Crate | Locked Version(s) | Authors / Contributors | License | Used By | Repository |",
            "|---|---|---|---|---|---|",
        ]
    )
    direct_grouped: dict[str, list[CrateMetadata]] = {}
    for (name, ver) in lock_crates:
        if name in direct_roles:
            direct_grouped.setdefault(name, []).append(resolved[(name, ver)])
    for name in sorted(direct_grouped, key=lambda n: (n.lower(), n)):
        metas = direct_grouped[name]
        vers = ", ".join(f"`{m.version}`" for m in metas)
        authors = _escape_md_cell(_clean_authors(metas[-1].authors))
        lic = _escape_md_cell(metas[-1].license)
        roles = ", ".join(f"`{r}`" for r in sorted(direct_roles[name]))
        repo = metas[-1].repository
        repo_cell = f"[{repo.removeprefix('https://')}]({repo})" if repo else "—"
        lines.append(
            f"| `{name}` | {vers} | {authors} | `{lic}` | {roles} | {repo_cell} |"
        )
    lines.extend(["", "---", ""])

    # 4. Transitive Cargo License Summary & Preserved Upstream Notices
    lic_counts: dict[str, int] = {}
    for key in lock_crates:
        lic = resolved[key].license
        lic_counts[lic] = lic_counts.get(lic, 0) + 1

    lines.extend(
        [
            "## 4. Transitive Cargo License Summary & Preserved Upstream Notices",
            "",
            f"All **{len(lock_crates)}** third-party Cargo packages resolved in `Cargo.lock` use permissive, OSI/FSF-compatible licenses verified against [`deny.toml`](deny.toml). No copyleft-only crates are used (dual-licensed `self_cell` `Apache-2.0 OR GPL-2.0-only` and `r-efi` `MIT OR Apache-2.0 OR LGPL-2.1-or-later` are used under `Apache-2.0` / `MIT`).",
            "",
            "| SPDX License Expression | Package Count |",
            "|---|---|",
        ]
    )
    for lic, count in sorted(lic_counts.items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"| `{_escape_md_cell(lic)}` | {count} |")

    lines.extend(
        [
            "",
            "### Required Upstream Attribution & Asset Notices",
            "",
            "- **`hayro-font` (`assets/LICENSE_FOXIT`)**: Embedded standard Type 1 `.pfb` fallback fonts extracted from PDFium — *Copyright 2014 PDFium Authors; Original code copyright 2014 Foxit Software Inc.* (3-clause BSD-style license).",
            "- **`hayro-cmap` (`assets/LICENSE.txt`)**: Embedded Adobe CMap tables — *Copyright 1990–2023 Adobe* (`BSD-3-Clause`).",
            "- **`hayro-interpret` & `hayro-jpeg2000`**: CMYK, CGATS001, ProPhoto, and LAB ICC profiles sourced from `Compact-ICC-Profiles` (`CC0-1.0`).",
            "- **`ring` & `rustls-webpki`**: *Copyright 2015–2025 Brian Smith* (`ISC`) and BoringSSL components (`Apache-2.0` / `ISC`).",
            "- **`fontdue`**: Incorporates portions from `rust-lang/libm` (`MIT`) and `xi-editor/xi-unicode` (`Apache-2.0`).",
            "- **`rustybuzz`**: Incorporates Universal Shaping Engine tables (`scripts/ms-use/COPYING`, *Copyright (c) Microsoft Corporation*, `MIT`).",
            "- **`cfg_aliases` (`NOTICES.md`)**: Incorporates `target_cfg!` macro portions from `tectonic_cfg_support` (`MIT`).",
            "- **`uds_windows` (`THIRDPARTYNOTICES`)**: Incorporates portions from `rust` (*Copyright 2016 The Rust Project Developers*, `MIT`), `mio` (*Copyright (c) 2014 Carl Lerche*, `MIT`), and `miow` (*Copyright (c) 2014 Alex Crichton*, `MIT`).",
            "- **`atomic-waker`, `crossbeam-channel`, `futures-lite`, `parking` (`LICENSE-THIRD-PARTY`)**: Incorporate portions from `tokio` / `futures-rs` (*Copyright (c) 2016 Alex Crichton / 2017 The Tokio Authors*, `MIT` / `Apache-2.0`).",
            "",
            "---",
            "",
        ]
    )

    # 5. Android Gradle & Web Runtime Dependencies
    lines.extend(
        [
            "## 5. Android Gradle & Web Runtime Dependencies",
            "",
            "### Android (`apps/papercraft-android/android/app/build.gradle.kts`)",
            "",
            "| Coordinate | Version | License |",
            "|---|---|---|",
        ]
    )
    for group, artifact, ver in gradle_deps:
        lines.append(f"| `{group}:{artifact}` | `{ver}` | `Apache-2.0` |")
    lines.extend(
        [
            "| `org.jetbrains.kotlin.android` *(Gradle plugin / stdlib)* | `2.0.21` | `Apache-2.0` |",
            "",
            "### Web (`apps/papercraft-web`)",
            "",
            "Compiled 100% from Rust to WebAssembly via `wasm-bindgen`, `js-sys`, `web-sys`, `wasm-bindgen-futures`, and `console_error_panic_hook`, packaged statically by Trunk. Zero npm packages, zero external JavaScript frameworks, and zero external CDN font/math requests at runtime.",
            "",
            "---",
            "",
        ]
    )

    # 6. Complete Cargo.lock Third-Party Crate Inventory
    lines.extend(
        [
            f"## 6. Complete `Cargo.lock` Third-Party Crate Inventory ({len(lock_crates)} packages)",
            "",
            "| Crate | Version | License | Repository |",
            "|---|---|---|---|",
        ]
    )
    for name, ver in lock_crates:
        meta = resolved[(name, ver)]
        lic = _escape_md_cell(meta.license)
        repo = meta.repository
        repo_cell = f"[{repo.removeprefix('https://')}]({repo})" if repo else "—"
        lines.append(f"| `{name}` | `{ver}` | `{lic}` | {repo_cell} |")

    lines.extend(
        [
            "",
            "---",
            "",
            "## 7. Key Non-MIT / Non-Apache Bundled License References",
            "",
            "- **SIL Open Font License Version 1.1 (`OFL-1.1`)** *(KaTeX Fonts via `ratex-katex-fonts`, Bricolage Grotesque, NotoEmoji-Regular & Noto Color Emoji)*: Full text preserved in [`crates/ui-egui/assets/fonts/OFL.txt`](crates/ui-egui/assets/fonts/OFL.txt), [`crates/ui-egui/assets/fonts/NotoEmoji-OFL.txt`](crates/ui-egui/assets/fonts/NotoEmoji-OFL.txt), and [`crates/ui-egui/assets/fonts/NotoColorEmoji-OFL.txt`](crates/ui-egui/assets/fonts/NotoColorEmoji-OFL.txt).",
            "- **Ubuntu Font Licence Version 1.0 (`Ubuntu-font-1.0`)** *(Ubuntu-Light via `epaint_default_fonts`)*: Summarized in [`NOTICE`](NOTICE).",
            "- **Bitstream Vera License** *(Hack-Regular basis via `epaint_default_fonts`)*: Copyright (c) 2003 Bitstream, Inc.; summarized in [`NOTICE`](NOTICE).",
            "- **ISC License (`ISC`)** *(Lucide Icons, `ring`, `rustls-webpki`, `untrusted`, `libloading`)*: Full Lucide & Feather notice preserved in [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE).",
            "",
        ]
    )
    return "\n".join(lines)


def generate_for_repo(
    repo_root: Path,
    *,
    registry_src_dirs: list[Path] | None = None,
    allow_cargo_metadata: bool = True,
) -> tuple[str, list[str]]:
    lock_crates = parse_cargo_lock(repo_root / "Cargo.lock")
    resolved = resolve_crate_metadata(
        repo_root,
        lock_crates,
        registry_src_dirs=registry_src_dirs,
        allow_cargo_metadata=allow_cargo_metadata,
    )
    gradle_path = (
        repo_root
        / "apps"
        / "papercraft-android"
        / "android"
        / "app"
        / "build.gradle.kts"
    )
    compliance_errors = check_license_compliance(resolved, repo_root / "deny.toml")
    compliance_errors.extend(check_android_foss_gradle_compliance(gradle_path))
    direct_roles = collect_direct_dependency_names(repo_root)
    gradle_deps = parse_android_gradle_deps(gradle_path)
    content = render_third_party_licenses(
        repo_root=repo_root,
        lock_crates=lock_crates,
        resolved=resolved,
        direct_roles=direct_roles,
        gradle_deps=gradle_deps,
    )
    return content, compliance_errors


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Regenerate or verify THIRD-PARTY-LICENSES.md from Cargo.lock."
    )
    parser.add_argument(
        "--repo-root",
        default=str(DEFAULT_REPO_ROOT),
        help="Path to PaperCraft repository root.",
    )
    parser.add_argument(
        "--output",
        default=None,
        help="Target output file (defaults to <repo-root>/THIRD-PARTY-LICENSES.md).",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify THIRD-PARTY-LICENSES.md is up to date and Cargo.lock complies with deny.toml.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        repo_root = Path(args.repo_root).resolve()
        out_path = (
            Path(args.output).resolve()
            if args.output
            else repo_root / "THIRD-PARTY-LICENSES.md"
        )
        content, compliance_errors = generate_for_repo(repo_root)
        if compliance_errors:
            print("License / FOSS compliance failures:", file=sys.stderr)
            for err in compliance_errors:
                print(f"  - {err}", file=sys.stderr)
            return 1

        if args.check:
            if not out_path.is_file():
                print(
                    f"Missing {out_path}; run `python -B .github/scripts/generate_third_party_licenses.py`.",
                    file=sys.stderr,
                )
                return 1
            existing = out_path.read_text(encoding="utf-8").replace("\r\n", "\n")
            if existing != content:
                print(
                    f"{out_path} is out of date with Cargo.lock. Run `python -B .github/scripts/generate_third_party_licenses.py`.",
                    file=sys.stderr,
                )
                return 1
            print(f"Verified {out_path.name} and Cargo.lock license compliance.")
            return 0

        out_path.write_text(content, encoding="utf-8", newline="\n")
        print(f"Generated {out_path.name} from Cargo.lock.")
        return 0
    except (OSError, RuntimeError, ValueError, tomllib.TOMLDecodeError) as exc:
        print(f"Third-party license generation failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

#!/usr/bin/env python3
"""Fill missing GitHub release notes and announce a published release in Discord."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

DISCORD_CHANNEL_ID = "1577082832881328184"
DISCORD_API_URL = (
    f"https://discord.com/api/v10/channels/{DISCORD_CHANNEL_ID}/messages"
)
GITHUB_API_URL = "https://api.github.com"
WEB_APP_URL = "https://web.papercraft.ink/"
DEFAULT_REPO_DIR = Path(__file__).resolve().parents[2]
DISCORD_MESSAGE_LIMIT = 2000
MAX_EVENT_BYTES = 2_000_000
MAX_RESPONSE_BYTES = 1_000_000
MAX_ATTEMPTS = 4
REQUEST_TIMEOUT_SECONDS = 30
GIT_TIMEOUT_SECONDS = 15
MAX_VERSION_TAG_LENGTH = 128
MAX_FALLBACK_COMMITS = 25

VERSION_TAG = re.compile(
    r"^[vV]?(?P<major>\d+)\.(?P<minor>\d+)\.(?P<patch>\d+)"
    r"(?:-(?P<pre>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+[0-9A-Za-z.-]+)?$"
)
SAFE_GIT_TAG = re.compile(r"^[0-9A-Za-z][0-9A-Za-z._/-]{0,127}$")
CATEGORY_ORDER = ("Features", "Improvements", "Bug Fixes")
CATEGORY_ALIASES = {
    "feature": "Features",
    "features": "Features",
    "new": "Features",
    "new features": "Features",
    "what's new": "Features",
    "improvement": "Improvements",
    "improvements": "Improvements",
    "changed": "Improvements",
    "changes": "Improvements",
    "other changes": "Improvements",
    "performance": "Improvements",
    "performance improvements": "Improvements",
    "refactoring": "Improvements",
    "bug fix": "Bug Fixes",
    "bug fixes": "Bug Fixes",
    "bugfixes": "Bug Fixes",
    "bugfix": "Bug Fixes",
    "bugs": "Bug Fixes",
    "fixes": "Bug Fixes",
}
SKIPPED_HEADINGS = {"new contributors", "full changelog"}
CONVENTIONAL_PREFIX = re.compile(
    r"^(?P<type>feat|feature|enhancement|fix|bugfix|hotfix|perf|refactor|"
    r"revert|improvement|improvements|chore|ci|docs?|documentation|build|"
    r"tests?|style|release)"
    r"(?:\((?P<scope>[^)]+)\))?!?:\s*",
    re.IGNORECASE,
)
EXCLUDED_TYPES = {
    "chore",
    "ci",
    "test",
    "tests",
    "style",
    "release",
}
TYPE_CATEGORIES = {
    "feat": "Features",
    "feature": "Features",
    "enhancement": "Features",
    "fix": "Bug Fixes",
    "bugfix": "Bug Fixes",
    "hotfix": "Bug Fixes",
    "perf": "Improvements",
    "refactor": "Improvements",
    "revert": "Improvements",
    "improvement": "Improvements",
    "improvements": "Improvements",
    "doc": "Improvements",
    "docs": "Improvements",
    "documentation": "Improvements",
}
RELEASE_SCOPES = {"release", "releases", "version"}
CI_SCOPES = {"ci", "actions", "workflow", "workflows", "github-actions"}
MERGE_SUBJECT = re.compile(
    r"^Merge\s+(?:pull\s+request\s+#\d+|branch\b|remote-tracking\s+branch\b|tag\b)",
    re.IGNORECASE,
)
RELEASE_BUMP_SUBJECT = re.compile(
    r"^(?:"
    r"(?:auto-?)?(?:bump|update|set|increment)\s+(?:the\s+)?"
    r"(?:app\s+|crate\s+|package\s+|workspace\s+|project\s+)?version\b"
    r"|version\s+bump\b"
    r"|(?:prepare|cut|tag)\s+(?:for\s+)?release\b"
    r"|update\s+changelog\b"
    r"|prepare\s+v?\d+\.\d+(?:\.\d+)?\b"
    r"|release\s+v?\d+\.\d+(?:\.\d+)?(?:-[0-9A-Za-z.-]+)?\b"
    r"|v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$"
    r")",
    re.IGNORECASE,
)
CI_ONLY_SUBJECT = re.compile(
    r"^(?:\[ci[- ]only\]|ci\s*[-:]\s*)",
    re.IGNORECASE,
)
GITHUB_GENERATED_MARKER = "<!-- Release notes generated"
PRESERVED_LOWERCASE_WORDS = {"iOS", "iPadOS", "macOS"}
FOLLOWUP_HEADING = re.compile(
    r"(?im)^#{1,3}\s+How to install and update PaperCraft on Android via Obtainium\s*$"
)


class ReleaseAutomationError(RuntimeError):
    """A release automation failure that is safe to show in workflow logs."""


def discord_length(text: str) -> int:
    """Return Discord's UTF-16 code-unit length for a message."""
    return len(text.encode("utf-16-le")) // 2


def should_suppress_embeds(tag: object) -> bool:
    """Show previews only for parseable releases whose patch component is zero."""
    if not isinstance(tag, str) or not tag or len(tag) > MAX_VERSION_TAG_LENGTH:
        return True
    match = VERSION_TAG.fullmatch(tag.strip())
    return match is None or int(match.group("patch")) > 0


def _explicit_stage_in_prerelease(prerelease: str | None) -> str | None:
    if not prerelease:
        return None
    for seg in prerelease.strip().lower().replace("-", ".").split("."):
        for keyword, label in (("alpha", "Alpha"), ("beta", "Beta")):
            if seg.startswith(keyword) and (
                len(seg) == len(keyword) or seg[len(keyword) :].isdigit()
            ):
                return label
    return None


def release_stage_label(tag: str) -> str:
    """Resolve 'Alpha' (<0.11.0), 'Beta' (0.11.x..0.99.x or pre-1.0.0 RC), or '' (Stable >=1.0.0)."""
    stripped = tag.strip()
    match = VERSION_TAG.fullmatch(stripped)
    if match is None:
        if re.search(r"-beta(?:[.\d-]|$)", stripped, flags=re.IGNORECASE):
            return "Beta"
        return "Alpha"

    prerelease = match.group("pre")
    explicit = _explicit_stage_in_prerelease(prerelease)
    if explicit is not None:
        return explicit

    major = int(match.group("major"))
    minor = int(match.group("minor"))
    if major >= 1:
        return "Beta" if prerelease else ""
    if minor >= 11:
        return "Beta"
    return "Alpha"


def is_safe_git_tag(tag: object) -> bool:
    """Validate that a tag is safe to pass to git commands."""
    if not isinstance(tag, str) or not tag or len(tag) > MAX_VERSION_TAG_LENGTH:
        return False
    if ".." in tag or "@{" in tag or tag.endswith(("/", ".lock", ".")):
        return False
    return SAFE_GIT_TAG.fullmatch(tag) is not None


def retry_delay(retry_after: str | None, attempt: int) -> float:
    if retry_after:
        try:
            return min(max(float(retry_after), 0.0), 30.0)
        except ValueError:
            pass
    return float(min(2**attempt, 15))


def api_request(
    *,
    method: str,
    url: str,
    token: str,
    authorization_scheme: str,
    service: str,
    payload: dict[str, Any] | None = None,
    github_api: bool = False,
) -> dict[str, Any]:
    """Send a bounded JSON request without logging credentials or payloads."""
    body = None
    if payload is not None:
        body = json.dumps(
            payload, ensure_ascii=False, separators=(",", ":")
        ).encode("utf-8")

    headers = {
        "Accept": "application/vnd.github+json" if github_api else "application/json",
        "Authorization": f"{authorization_scheme} {token}",
        "Content-Type": "application/json; charset=utf-8",
        "User-Agent": "PaperCraft-Release-Automation",
    }
    if github_api:
        headers["X-GitHub-Api-Version"] = "2022-11-28"

    for attempt in range(MAX_ATTEMPTS):
        request = Request(url, data=body, headers=headers, method=method)
        try:
            with urlopen(request, timeout=REQUEST_TIMEOUT_SECONDS) as response:
                response_body = response.read(MAX_RESPONSE_BYTES + 1)
                if len(response_body) > MAX_RESPONSE_BYTES:
                    raise ReleaseAutomationError(
                        f"{service} API response exceeded the size limit."
                    )
                if not response_body:
                    return {}
                parsed = json.loads(response_body.decode("utf-8"))
                if not isinstance(parsed, dict):
                    raise ReleaseAutomationError(
                        f"{service} API returned an unexpected response."
                    )
                return parsed
        except HTTPError as error:
            status = error.code
            retry_after = error.headers.get("Retry-After")
            error.close()
            if status in {429, 500, 502, 503, 504} and attempt + 1 < MAX_ATTEMPTS:
                time.sleep(retry_delay(retry_after, attempt))
                continue
            raise ReleaseAutomationError(
                f"{service} API request failed with HTTP {status}."
            ) from None
        except URLError as error:
            if attempt + 1 < MAX_ATTEMPTS:
                time.sleep(retry_delay(None, attempt))
                continue
            reason = str(error.reason).replace("\r", " ").replace("\n", " ")[:200]
            raise ReleaseAutomationError(
                f"{service} API request failed: {reason}"
            ) from None
        except (UnicodeDecodeError, json.JSONDecodeError):
            raise ReleaseAutomationError(
                f"{service} API returned invalid JSON."
            ) from None

    raise ReleaseAutomationError(f"{service} API request exhausted its retries.")


def github_request(
    *,
    method: str,
    repository: str,
    path: str,
    token: str,
    payload: dict[str, Any] | None = None,
) -> dict[str, Any]:
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repository):
        raise ReleaseAutomationError("GITHUB_REPOSITORY has an invalid format.")
    owner, repo = repository.split("/", 1)
    url = (
        f"{GITHUB_API_URL}/repos/{quote(owner, safe='')}/{quote(repo, safe='')}"
        f"{path}"
    )
    return api_request(
        method=method,
        url=url,
        token=token,
        authorization_scheme="Bearer",
        service="GitHub",
        payload=payload,
        github_api=True,
    )


def capitalize_first(text: str) -> str:
    """Capitalize the first character unless it starts with a mixed-case brand."""
    if not text:
        return text
    first_word = text.split(maxsplit=1)[0]
    if first_word in PRESERVED_LOWERCASE_WORDS:
        return text
    if text[0].islower():
        return text[0].upper() + text[1:]
    return text


def strip_commit_artifacts(text: str) -> str:
    """Strip commit hashes, PR numbers, author handles, CI markers, and link syntax."""
    summary = re.sub(r"\[([^]]+)]\([^)]+\)", r"\1", text.strip())
    summary = re.sub(
        r"\s*[\[\(]\s*(?:skip\s+ci|ci\s+skip|no\s+ci|skip\s+actions)\s*[\]\)]",
        "",
        summary,
        flags=re.IGNORECASE,
    )
    for _ in range(6):
        updated = summary.strip()
        updated = re.sub(
            r"^(?:\[(?=[0-9a-f]*\d)[0-9a-f]{7,40}\]"
            r"|\((?=[0-9a-f]*\d)[0-9a-f]{7,40}\)"
            r"|(?=[0-9a-f]*\d)[0-9a-f]{7,40}"
            r"|[0-9a-f]{40})(?:\s*[-:]\s*|\s+)",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s+by\s+@[A-Za-z0-9_.-]+(?:\[bot\])?"
            r"(?:\s+in\s+(?:https?://\S+|#\d+))?\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s+in\s+https?://github\.com/\S+/pull/\d+\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s+\(by\s+@[A-Za-z0-9_.-]+(?:\[bot\])?\)\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s*\(\s*@[A-Za-z0-9_.-]+(?:\[bot\])?"
            r"(?:\s*,\s*@[A-Za-z0-9_.-]+(?:\[bot\])?)*\s*\)\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s*(?:\(#\d+(?:\s*,\s*#\d+)*\)"
            r"|\[#\d+(?:\s*,\s*#\d+)*\]"
            r"|\bPR\s*#\d+)\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        updated = re.sub(
            r"\s*(?:\((?=[0-9a-f]*\d)[0-9a-f]{7,40}\)"
            r"|\[(?=[0-9a-f]*\d)[0-9a-f]{7,40}\]"
            r"|[-—]\s+(?=[0-9a-f]*\d)[0-9a-f]{7,40})\s*$",
            "",
            updated,
            flags=re.IGNORECASE,
        )
        if updated == summary:
            break
        summary = updated
    return re.sub(r"\s+", " ", summary).strip()


def clean_summary_details(text: str) -> tuple[str, str | None, str | None]:
    """Return cleaned bullet text, Conventional Commit type, and optional scope."""
    summary = strip_commit_artifacts(text)

    change_type: str | None = None
    scope: str | None = None
    prefix = CONVENTIONAL_PREFIX.match(summary)
    if prefix:
        change_type = prefix.group("type").casefold()
        raw_scope = prefix.group("scope")
        if isinstance(raw_scope, str) and raw_scope.strip():
            scope = raw_scope.strip().casefold()
        summary = strip_commit_artifacts(summary[prefix.end() :])

    return capitalize_first(summary), change_type, scope


def clean_summary(text: str) -> tuple[str, str | None]:
    """Remove generated attribution and return its Conventional Commit type."""
    summary, change_type, _scope = clean_summary_details(text)
    return summary, change_type


def is_boilerplate_only(body: str) -> bool:
    """Return True when body is empty or only GitHub auto-generated boilerplate."""
    stripped = re.sub(r"<!--.*?-->", "", body, flags=re.DOTALL)
    for raw_line in stripped.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw_line.strip()
        if not line:
            continue
        heading = re.match(r"^#{1,6}\s+(.+?)\s*#*\s*$", line)
        if not heading:
            heading = re.match(r"^\*\*([^*]+)\*\*:?\s*$", line)
        if heading:
            title = heading.group(1).strip().rstrip(":").casefold()
            if (
                title in SKIPPED_HEADINGS
                or title in CATEGORY_ALIASES
                or title == "what's changed"
            ):
                continue
            return False
        if re.match(
            r"^(?:\*\*Full Changelog\*\*|Full Changelog)\s*:",
            line,
            flags=re.IGNORECASE,
        ):
            continue
        if re.match(
            r"^(?:[-*+]|•)\s+@\S+\s+made\s+their\s+first\s+contribution\b",
            line,
            flags=re.IGNORECASE,
        ):
            continue
        return False
    return True


def split_discord_followup(body: str) -> tuple[str, str | None]:
    """Split optional post-release Obtainium install guide from categorized notes."""
    normalized = body.replace("\r\n", "\n").replace("\r", "\n")
    match = FOLLOWUP_HEADING.search(normalized)
    if match is None:
        return normalized, None

    main_lines = normalized[: match.start()].rstrip().splitlines()
    while main_lines and re.fullmatch(r"\s*(?:---+|\*\*\*+|___+)\s*", main_lines[-1]):
        main_lines.pop()
    main_part = "\n".join(main_lines).rstrip()
    followup = normalized[match.start() :].strip()
    return main_part, (followup or None)


def parse_release_notes(body: str) -> dict[str, list[str]]:
    """Convert GitHub or hand-written Markdown notes into clean categories."""
    notes_body, _ = split_discord_followup(body)
    categories: dict[str, list[str]] = {name: [] for name in CATEGORY_ORDER}
    seen: set[tuple[str, str]] = set()
    current_category = None
    skip_section = False

    body = re.sub(r"<!--.*?-->", "", notes_body, flags=re.DOTALL)
    for raw_line in body.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw_line.strip()
        heading = re.match(r"^#{1,6}\s+(.+?)\s*#*\s*$", line)
        if not heading:
            heading = re.match(r"^\*\*([^*]+)\*\*:?\s*$", line)
        if heading:
            title = heading.group(1).strip().rstrip(":").casefold()
            skip_section = title in SKIPPED_HEADINGS
            current_category = CATEGORY_ALIASES.get(title)
            continue
        if re.match(
            r"^(?:\*\*Full Changelog\*\*|Full Changelog)\s*:",
            line,
            flags=re.IGNORECASE,
        ):
            skip_section = True
            current_category = None
            continue
        if skip_section:
            continue

        bullet = re.match(r"^(?:[-*+]|•)\s+(.+?)\s*$", line)
        if not bullet:
            continue
        raw_bullet = bullet.group(1).strip()
        if re.match(
            r"^@\S+\s+made\s+their\s+first\s+contribution\b",
            raw_bullet,
            flags=re.IGNORECASE,
        ):
            continue
        summary, change_type = clean_summary(raw_bullet)
        if not summary or change_type in EXCLUDED_TYPES:
            continue

        category = (
            TYPE_CATEGORIES.get(change_type or "")
            or current_category
            or "Improvements"
        )
        key = (category, summary.casefold())
        if key not in seen:
            categories[category].append(summary)
            seen.add(key)

    return {name: items for name, items in categories.items() if items}


def run_git(args: list[str], *, repo_dir: Path | None = None) -> str | None:
    """Run a read-only git command safely and return stdout on success."""
    cwd = repo_dir or DEFAULT_REPO_DIR
    if not cwd.exists():
        return None
    try:
        result = subprocess.run(
            ["git", *args],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=GIT_TIMEOUT_SECONDS,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if result.returncode != 0:
        return None
    return result.stdout


def find_previous_tag(tag: str, *, repo_dir: Path | None = None) -> str | None:
    """Resolve the previous tag reachable from `<tag>^`."""
    if not is_safe_git_tag(tag):
        return None
    resolved = run_git(
        ["rev-parse", "--verify", "--quiet", f"{tag}^{{commit}}"],
        repo_dir=repo_dir,
    )
    if resolved is None:
        return None

    queries: list[list[str]] = []
    if tag.lower().startswith("v"):
        queries.append(
            ["describe", "--tags", "--abbrev=0", "--match", "v*", f"{tag}^"]
        )
    queries.append(["describe", "--tags", "--abbrev=0", f"{tag}^"])

    for query in queries:
        output = run_git(query, repo_dir=repo_dir)
        if output is not None:
            candidate = output.strip()
            if is_safe_git_tag(candidate) and candidate != tag:
                return candidate
    return None


def read_git_commit_subjects(
    tag: str, *, repo_dir: Path | None = None
) -> list[str]:
    """Read non-merge commit subjects between the previous tag and `<tag>`."""
    if not is_safe_git_tag(tag):
        return []
    resolved = run_git(
        ["rev-parse", "--verify", "--quiet", f"{tag}^{{commit}}"],
        repo_dir=repo_dir,
    )
    if resolved is None:
        return []

    prev_tag = find_previous_tag(tag, repo_dir=repo_dir)
    if prev_tag:
        cmd = [
            "log",
            "--no-merges",
            "--reverse",
            "--pretty=format:%s",
            f"{prev_tag}..{tag}",
        ]
    else:
        cmd = [
            "log",
            "--no-merges",
            "--reverse",
            "--pretty=format:%s",
            "-n",
            str(MAX_FALLBACK_COMMITS),
            tag,
        ]
    output = run_git(cmd, repo_dir=repo_dir)
    if not output:
        return []
    return [line.strip() for line in output.splitlines() if line.strip()]


def is_excluded_git_commit(
    raw_subject: str,
    summary: str,
    change_type: str | None,
    scope: str | None,
) -> bool:
    """Exclude merge, release, version-bump, and CI-only commits from fallback."""
    stripped = raw_subject.strip()
    if not summary or MERGE_SUBJECT.match(stripped):
        return True
    if change_type in {"release", "ci"}:
        return True
    if scope is not None:
        scope_parts = {part.strip() for part in scope.split(",") if part.strip()}
        if scope_parts & RELEASE_SCOPES or scope_parts <= CI_SCOPES:
            return True
    if CI_ONLY_SUBJECT.match(stripped):
        return True
    if change_type in {None, "chore", "build"} and RELEASE_BUMP_SUBJECT.match(
        summary
    ):
        return True
    return False


def commits_to_categories(subjects: list[str]) -> dict[str, list[str]]:
    """Group and clean commit subjects into Features, Improvements, and Bug Fixes."""
    categories: dict[str, list[str]] = {name: [] for name in CATEGORY_ORDER}
    seen: set[tuple[str, str]] = set()

    for subject in subjects:
        summary, change_type, scope = clean_summary_details(subject)
        if is_excluded_git_commit(subject, summary, change_type, scope):
            continue
        category = TYPE_CATEGORIES.get(change_type or "", "Improvements")
        key = (category, summary.casefold())
        if key not in seen:
            categories[category].append(summary)
            seen.add(key)

    return {name: items for name, items in categories.items() if items}


def git_commit_categories(
    tag: str, *, repo_dir: Path | None = None
) -> dict[str, list[str]]:
    """Extract categorized release items from git commits for `<tag>`."""
    subjects = read_git_commit_subjects(tag, repo_dir=repo_dir)
    if not subjects:
        return {}
    return commits_to_categories(subjects)


def render_markdown_release_notes(
    categories: dict[str, list[str]],
    *,
    repository: str = "",
    prev_tag: str = "",
    tag: str = "",
) -> str:
    """Render categorized items as clean GitHub-compatible Markdown release notes."""
    sections = ["## What's Changed"]
    for category in CATEGORY_ORDER:
        bullets = categories.get(category, [])
        if bullets:
            sections.append(
                f"### {category}\n" + "\n".join(f"* {item}" for item in bullets)
            )
    if (
        repository
        and re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repository)
        and is_safe_git_tag(prev_tag)
        and is_safe_git_tag(tag)
    ):
        sections.append(
            "**Full Changelog**: "
            f"https://github.com/{repository}/compare/"
            f"{quote(prev_tag, safe='')}...{quote(tag, safe='')}"
        )
    return "\n\n".join(sections)


def ensure_release_notes(
    release: dict[str, Any],
    repository: str,
    github_token: str,
    *,
    repo_dir: Path | None = None,
) -> str:
    """Preserve structured notes or fill missing/boilerplate notes via GitHub or git."""
    raw_body = release.get("body")
    body = raw_body if isinstance(raw_body, str) else ""
    if body.strip() and parse_release_notes(body):
        return body

    release_id = release.get("id")
    tag = release.get("tag_name")
    if isinstance(release_id, bool) or not isinstance(release_id, int):
        raise ReleaseAutomationError("The release event has no valid release ID.")
    if not isinstance(tag, str) or not tag.strip():
        raise ReleaseAutomationError("The release event has no valid version tag.")
    tag = tag.strip()

    if not body.strip():
        generation_payload: dict[str, Any] = {"tag_name": tag}
        target = release.get("target_commitish")
        if isinstance(target, str) and target.strip():
            generation_payload["target_commitish"] = target

        generated = github_request(
            method="POST",
            repository=repository,
            path="/releases/generate-notes",
            token=github_token,
            payload=generation_payload,
        )
        generated_body = generated.get("body")
        if isinstance(generated_body, str) and generated_body.strip():
            if parse_release_notes(generated_body):
                github_request(
                    method="PATCH",
                    repository=repository,
                    path=f"/releases/{release_id}",
                    token=github_token,
                    payload={"body": generated_body},
                )
                return generated_body
            body = generated_body

    categories = git_commit_categories(tag, repo_dir=repo_dir)
    if categories:
        prev_tag = find_previous_tag(tag, repo_dir=repo_dir) or ""
        fallback_body = render_markdown_release_notes(
            categories,
            repository=repository,
            prev_tag=prev_tag,
            tag=tag,
        )
        original_empty_or_generated = (
            not isinstance(raw_body, str)
            or not raw_body.strip()
            or is_boilerplate_only(raw_body)
            or GITHUB_GENERATED_MARKER in raw_body
        )
        if original_empty_or_generated:
            github_request(
                method="PATCH",
                repository=repository,
                path=f"/releases/{release_id}",
                token=github_token,
                payload={"body": fallback_body},
            )
        return fallback_body

    if body.strip():
        return body
    raise ReleaseAutomationError("GitHub generated empty release notes.")


def _fallback_release_summary(tag: str) -> str:
    stage = release_stage_label(tag)
    if stage:
        return f"See the full release notes for details about this {stage.lower()} release."
    return "See the full release notes for details about this release."


def render_announcement(
    tag: str, release_url: str, categories: dict[str, list[str]]
) -> str:
    stage = release_stage_label(tag)
    header = f"**PaperCraft {tag} {stage}**" if stage else f"**PaperCraft {tag}**"
    parts = [header]
    for category in CATEGORY_ORDER:
        bullets = categories.get(category, [])
        if bullets:
            parts.append(
                f"**{category}**\n"
                + "\n".join(f"• {summary}" for summary in bullets)
            )
    parts.append(
        f"**Download:** {release_url}\n**Try on the Web:** {WEB_APP_URL}"
    )
    return "\n\n".join(parts)


def build_announcement(
    tag: str,
    release_url: str,
    body: str,
    *,
    repo_dir: Path | None = None,
) -> str:
    """Keep complete bullets and both footer links within Discord's limit."""
    categories = parse_release_notes(body)
    if not categories:
        categories = git_commit_categories(tag, repo_dir=repo_dir)
    if not categories:
        categories = {
            "Improvements": [_fallback_release_summary(tag)]
        }

    message = render_announcement(tag, release_url, categories)
    if discord_length(message) <= DISCORD_MESSAGE_LIMIT:
        return message

    selected: dict[str, list[str]] = {}
    exhausted: set[str] = set()
    max_items = max((len(items) for items in categories.values()), default=0)
    for index in range(max_items):
        for category in CATEGORY_ORDER:
            if category in exhausted:
                continue
            items = categories.get(category, [])
            if index >= len(items):
                exhausted.add(category)
                continue
            trial = {name: list(vals) for name, vals in selected.items()}
            trial.setdefault(category, []).append(items[index])
            candidate = render_announcement(tag, release_url, trial)
            if discord_length(candidate) <= DISCORD_MESSAGE_LIMIT:
                selected = trial
            else:
                exhausted.add(category)

    if selected:
        return render_announcement(tag, release_url, selected)

    fallback = {
        "Improvements": [_fallback_release_summary(tag)]
    }
    message = render_announcement(tag, release_url, fallback)
    if discord_length(message) <= DISCORD_MESSAGE_LIMIT:
        return message
    raise ReleaseAutomationError(
        "The release title and links exceed Discord's message limit."
    )


def build_discord_payload(tag: str, content: str) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "content": content,
        "allowed_mentions": {"parse": []},
    }
    if should_suppress_embeds(tag):
        payload["flags"] = 4
    return payload


def load_event() -> dict[str, Any]:
    event_path_value = os.environ.get("GITHUB_EVENT_PATH", "")
    if not event_path_value:
        raise ReleaseAutomationError("GITHUB_EVENT_PATH is not configured.")
    event_path = Path(event_path_value)
    if event_path.stat().st_size > MAX_EVENT_BYTES:
        raise ReleaseAutomationError("The release event exceeded the size limit.")
    with event_path.open("r", encoding="utf-8") as event_file:
        event = json.load(event_file)
    if not isinstance(event, dict):
        raise ReleaseAutomationError("The workflow event has an invalid format.")
    return event


def fetch_release_by_id(
    release_id_value: object, repository: str, github_token: str
) -> dict[str, Any]:
    try:
        release_id = int(str(release_id_value))
    except (TypeError, ValueError):
        raise ReleaseAutomationError(
            "The event has neither a release nor a valid release_id input."
        ) from None
    if release_id <= 0:
        raise ReleaseAutomationError("The release_id input must be positive.")

    release = github_request(
        method="GET",
        repository=repository,
        path=f"/releases/{release_id}",
        token=github_token,
    )
    if not release:
        raise ReleaseAutomationError("GitHub returned an empty release.")
    return release


def event_release(
    event: dict[str, Any], repository: str, github_token: str
) -> dict[str, Any]:
    release = event.get("release")
    if isinstance(release, dict):
        return release

    inputs = event.get("inputs")
    release_id_value = inputs.get("release_id") if isinstance(inputs, dict) else None
    return fetch_release_by_id(release_id_value, repository, github_token)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Ensure release notes and announce a PaperCraft release."
    )
    parser.add_argument(
        "--ensure-notes-only",
        action="store_true",
        help="Populate missing or boilerplate GitHub release notes without posting to Discord.",
    )
    parser.add_argument(
        "--release-id",
        type=str,
        default=None,
        help="Optional GitHub release ID to fetch directly instead of reading GITHUB_EVENT_PATH.",
    )
    return parser.parse_args(argv or [])


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        repository = os.environ.get("GITHUB_REPOSITORY", "")
        github_token = os.environ.get("GH_TOKEN", "")
        if not github_token.strip():
            raise ReleaseAutomationError("GH_TOKEN is not configured.")

        discord_token = ""
        if not args.ensure_notes_only:
            discord_token = os.environ.get("DISCORD_BOT_TOKEN", "")
            if not discord_token.strip():
                raise ReleaseAutomationError("DISCORD_BOT_TOKEN is not configured.")

        if args.release_id is not None:
            release = fetch_release_by_id(
                args.release_id, repository, github_token
            )
        else:
            release = event_release(load_event(), repository, github_token)

        tag = release.get("tag_name")
        if not isinstance(tag, str) or not tag.strip():
            raise ReleaseAutomationError("The release event has no valid version tag.")
        tag = tag.strip()

        body = ensure_release_notes(release, repository, github_token)
        if args.ensure_notes_only:
            print(f"Verified release notes for PaperCraft {tag}.")
            return 0

        if release.get("draft"):
            print(f"Skipping Discord announcement for draft release {tag}.")
            return 0
        if release.get("prerelease"):
            print(f"Skipping Discord announcement for prerelease {tag}.")
            return 0

        release_url = release.get("html_url")
        if not isinstance(release_url, str) or not release_url.startswith(
            "https://github.com/"
        ):
            release_url = (
                f"https://github.com/{repository}/releases/tag/{quote(tag, safe='')}"
            )
        if re.search(r"[\r\n]", release_url):
            raise ReleaseAutomationError("The release URL contains invalid characters.")

        content = build_announcement(tag, release_url, body)
        api_request(
            method="POST",
            url=DISCORD_API_URL,
            token=discord_token,
            authorization_scheme="Bot",
            service="Discord",
            payload=build_discord_payload(tag, content),
        )
        print(
            f"Announced PaperCraft {tag} in Discord "
            f"({discord_length(content)}/{DISCORD_MESSAGE_LIMIT} characters)."
        )
        _, followup = split_discord_followup(body)
        if followup and discord_length(followup) <= DISCORD_MESSAGE_LIMIT:
            api_request(
                method="POST",
                url=DISCORD_API_URL,
                token=discord_token,
                authorization_scheme="Bot",
                service="Discord",
                payload={"content": followup, "allowed_mentions": {"parse": []}},
            )
            print(
                f"Posted Obtainium Android guide follow-up in Discord "
                f"({discord_length(followup)}/{DISCORD_MESSAGE_LIMIT} characters)."
            )
        return 0
    except (
        ReleaseAutomationError,
        OSError,
        ValueError,
        json.JSONDecodeError,
    ) as error:
        print(f"Release announcement failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

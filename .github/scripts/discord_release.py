#!/usr/bin/env python3
"""Fill missing GitHub release notes and announce a published release in Discord."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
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
DISCORD_MESSAGE_LIMIT = 2000
MAX_EVENT_BYTES = 2_000_000
MAX_RESPONSE_BYTES = 1_000_000
MAX_ATTEMPTS = 4
REQUEST_TIMEOUT_SECONDS = 30
MAX_VERSION_TAG_LENGTH = 128

VERSION_TAG = re.compile(
    r"^[vV]?\d+\.\d+\.(?P<patch>\d+)"
    r"(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)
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
    "other changes": "Improvements",
    "performance": "Improvements",
    "performance improvements": "Improvements",
    "refactoring": "Improvements",
    "bug fix": "Bug Fixes",
    "bug fixes": "Bug Fixes",
    "bugfixes": "Bug Fixes",
    "bugs": "Bug Fixes",
    "fixes": "Bug Fixes",
}
SKIPPED_HEADINGS = {"new contributors", "full changelog"}
CONVENTIONAL_PREFIX = re.compile(
    r"^(?P<type>feat|fix|perf|refactor|revert|chore|ci|docs?|build|tests?|style)"
    r"(?:\([^)]+\))?!?:\s*",
    re.IGNORECASE,
)
EXCLUDED_TYPES = {"chore", "ci", "doc", "docs", "build", "test", "tests", "style"}
TYPE_CATEGORIES = {
    "feat": "Features",
    "fix": "Bug Fixes",
    "perf": "Improvements",
    "refactor": "Improvements",
    "revert": "Improvements",
}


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


def ensure_release_notes(
    release: dict[str, Any], repository: str, github_token: str
) -> str:
    """Generate notes only when the published release has no custom body."""
    body = release.get("body")
    if isinstance(body, str) and body.strip():
        return body

    release_id = release.get("id")
    tag = release.get("tag_name")
    if isinstance(release_id, bool) or not isinstance(release_id, int):
        raise ReleaseAutomationError("The release event has no valid release ID.")
    if not isinstance(tag, str) or not tag.strip():
        raise ReleaseAutomationError("The release event has no valid version tag.")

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
    if not isinstance(generated_body, str) or not generated_body.strip():
        raise ReleaseAutomationError("GitHub generated empty release notes.")

    github_request(
        method="PATCH",
        repository=repository,
        path=f"/releases/{release_id}",
        token=github_token,
        payload={"body": generated_body},
    )
    return generated_body


def clean_summary(text: str) -> tuple[str, str | None]:
    """Remove generated attribution and return its Conventional Commit type."""
    summary = re.sub(
        r"\s+by\s+@.+?\s+in\s+https?://\S+\s*$",
        "",
        text.strip(),
        flags=re.IGNORECASE,
    )
    summary = re.sub(r"\s*\(#\d+\)\s*$", "", summary)
    summary = re.sub(r"\[([^]]+)]\([^)]+\)", r"\1", summary)
    summary = re.sub(r"\s+", " ", summary).strip()

    change_type = None
    prefix = CONVENTIONAL_PREFIX.match(summary)
    if prefix:
        change_type = prefix.group("type").casefold()
        summary = summary[prefix.end() :].strip()
    return summary, change_type


def parse_release_notes(body: str) -> dict[str, list[str]]:
    """Convert GitHub or hand-written Markdown notes into clean categories."""
    categories: dict[str, list[str]] = {name: [] for name in CATEGORY_ORDER}
    seen: set[tuple[str, str]] = set()
    current_category = None
    skip_section = False

    body = re.sub(r"<!--.*?-->", "", body, flags=re.DOTALL)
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
        if re.match(r"^\*\*Full Changelog\*\*", line, flags=re.IGNORECASE):
            skip_section = True
            current_category = None
            continue
        if skip_section:
            continue

        bullet = re.match(r"^(?:[-*+]|•)\s+(.+?)\s*$", line)
        if not bullet:
            continue
        summary, change_type = clean_summary(bullet.group(1))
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


def render_announcement(
    tag: str, release_url: str, categories: dict[str, list[str]]
) -> str:
    parts = [f"**PaperCraft {tag} Alpha**"]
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


def build_announcement(tag: str, release_url: str, body: str) -> str:
    """Keep complete bullets and both footer links within Discord's limit."""
    categories = parse_release_notes(body)
    if not categories:
        categories = {
            "Improvements": [
                "See the full release notes for details about this alpha release."
            ]
        }

    message = render_announcement(tag, release_url, categories)
    if discord_length(message) <= DISCORD_MESSAGE_LIMIT:
        return message

    selected: dict[str, list[str]] = {}
    for category in CATEGORY_ORDER:
        for summary in categories.get(category, []):
            trial = {name: list(items) for name, items in selected.items()}
            trial.setdefault(category, []).append(summary)
            candidate = render_announcement(tag, release_url, trial)
            if discord_length(candidate) > DISCORD_MESSAGE_LIMIT:
                if selected:
                    return render_announcement(tag, release_url, selected)
                fallback = {
                    "Improvements": [
                        "See the full release notes for details about this alpha release."
                    ]
                }
                message = render_announcement(tag, release_url, fallback)
                if discord_length(message) <= DISCORD_MESSAGE_LIMIT:
                    return message
                raise ReleaseAutomationError(
                    "The release title and links exceed Discord's message limit."
                )
            selected = trial

    return render_announcement(tag, release_url, selected)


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


def event_release(
    event: dict[str, Any], repository: str, github_token: str
) -> dict[str, Any]:
    release = event.get("release")
    if isinstance(release, dict):
        return release

    inputs = event.get("inputs")
    release_id_value = inputs.get("release_id") if isinstance(inputs, dict) else None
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


def main() -> int:
    try:
        discord_token = os.environ.get("DISCORD_BOT_TOKEN", "")
        if not discord_token.strip():
            raise ReleaseAutomationError("DISCORD_BOT_TOKEN is not configured.")
        repository = os.environ.get("GITHUB_REPOSITORY", "")
        github_token = os.environ.get("GH_TOKEN", "")
        if not github_token.strip():
            raise ReleaseAutomationError("GH_TOKEN is not configured.")
        release = event_release(load_event(), repository, github_token)

        tag = release.get("tag_name")
        if not isinstance(tag, str) or not tag.strip():
            raise ReleaseAutomationError("The release event has no valid version tag.")
        tag = tag.strip()
        release_url = release.get("html_url")
        if not isinstance(release_url, str) or not release_url.startswith(
            "https://github.com/"
        ):
            release_url = (
                f"https://github.com/{repository}/releases/tag/{quote(tag, safe='')}"
            )
        if re.search(r"[\r\n]", release_url):
            raise ReleaseAutomationError("The release URL contains invalid characters.")

        if not isinstance(release.get("body"), str) or not release["body"].strip():
            body = ensure_release_notes(release, repository, github_token)
        else:
            body = release["body"]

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
    sys.exit(main())

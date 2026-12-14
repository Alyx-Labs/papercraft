#!/usr/bin/env python3
"""Publish or update a GitHub Release deterministically without draft duplication."""

from __future__ import annotations

import argparse
from collections.abc import Callable
import json
import mimetypes
import os
from pathlib import Path
import re
import sys
import time
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

sys.dont_write_bytecode = True

GITHUB_API_URL = "https://api.github.com"
GITHUB_UPLOADS_URL = "https://uploads.github.com"
MAX_ATTEMPTS = 4
MAX_PAGES = 10
PER_PAGE = 100
API_TIMEOUT_SECONDS = 30
UPLOAD_TIMEOUT_SECONDS = 120
MAX_RESPONSE_BYTES = 10_000_000
MAX_NAME_LEN = 256

REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
TAG_RE = re.compile(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$")


class PublishReleaseError(RuntimeError):
    """Error safe to print in CI logs without leaking credentials."""


class _HttpStatusError(Exception):
    def __init__(self, status: int, detail: str, retry_after: str | None = None) -> None:
        super().__init__(detail)
        self.status = status
        self.detail = detail
        self.retry_after = retry_after


class _TransportError(Exception):
    def __init__(self, reason: str) -> None:
        super().__init__(reason)
        self.reason = reason


TransportFn = Callable[[str, str, dict[str, str], bytes | None, int], tuple[int, dict[str, str], bytes]]


def validate_repository(repo: str) -> str:
    clean = repo.strip()
    if not REPO_RE.fullmatch(clean):
        raise PublishReleaseError(
            f"Invalid repository {repo!r}; pass --repo owner/name or set GITHUB_REPOSITORY."
        )
    return clean


def validate_tag(tag: str) -> str:
    clean = tag.strip()
    if not TAG_RE.fullmatch(clean):
        raise PublishReleaseError(f"Invalid release tag {tag!r}; expected vX.Y.Z[-pre].")
    return clean


def validate_name(name: str) -> str:
    clean = name.strip()
    if (
        not clean
        or any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in clean)
        or len(clean) > MAX_NAME_LEN
    ):
        raise PublishReleaseError(
            f"Release name must be a single non-empty line up to {MAX_NAME_LEN} characters."
        )
    return clean


def parse_bool_flag(raw: str, *, flag_name: str) -> bool:
    norm = raw.strip().lower()
    if norm in {"true", "1", "yes"}:
        return True
    if norm in {"false", "0", "no"}:
        return False
    raise PublishReleaseError(f"Invalid boolean for {flag_name}: {raw!r} (expected true or false).")


def resolve_token(explicit_token: str | None = None) -> str:
    raw = (
        explicit_token
        if explicit_token is not None
        else (os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or "")
    )
    clean = raw.strip()
    if not clean:
        raise PublishReleaseError(
            "GH_TOKEN or GITHUB_TOKEN is required to publish GitHub Releases."
        )
    return clean


def _sanitize_error_text(raw: str, *, token: str) -> str:
    clean = raw.replace("\r", " ").replace("\n", " ").strip()
    if token:
        clean = clean.replace(token, "[REDACTED]")
    return clean[:300]


def retry_delay(retry_after: str | None, attempt: int) -> float:
    if retry_after:
        try:
            return min(max(float(retry_after), 0.0), 30.0)
        except ValueError:
            pass
    return float(min(2**attempt, 15))


def _default_transport(
    method: str,
    url: str,
    headers: dict[str, str],
    body: bytes | None,
    timeout: int,
) -> tuple[int, dict[str, str], bytes]:
    req = Request(url, data=body, headers=headers, method=method)
    try:
        with urlopen(req, timeout=timeout) as resp:
            raw = resp.read(MAX_RESPONSE_BYTES + 1)
            if len(raw) > MAX_RESPONSE_BYTES:
                raise PublishReleaseError("GitHub API response exceeded the size limit.")
            resp_headers = {k.lower(): v for k, v in resp.headers.items()}
            return resp.status, resp_headers, raw
    except HTTPError as err:
        try:
            detail_raw = err.read(4096)
            detail = detail_raw.decode("utf-8", errors="replace")
        except Exception:
            detail = ""
        retry_after = err.headers.get("Retry-After") if err.headers else None
        status = err.code
        err.close()
        raise _HttpStatusError(status=status, detail=detail, retry_after=retry_after) from None
    except URLError as err:
        raise _TransportError(str(err.reason)) from None


def _build_headers(
    token: str,
    *,
    content_type: str | None = None,
    content_length: int | None = None,
) -> dict[str, str]:
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token}",
        "User-Agent": "PaperCraft-Release-Automation",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if content_type:
        headers["Content-Type"] = content_type
    if content_length is not None:
        headers["Content-Length"] = str(content_length)
    return headers


def _api_json(
    method: str,
    url: str,
    *,
    token: str,
    payload: dict[str, Any] | None = None,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
    allow_404: bool = False,
) -> Any:
    send = transport or _default_transport
    body = (
        json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        if payload is not None
        else None
    )
    headers = _build_headers(
        token,
        content_type="application/json; charset=utf-8" if body is not None else None,
        content_length=len(body) if body is not None else None,
    )

    for attempt in range(MAX_ATTEMPTS):
        try:
            _status, _resp_headers, raw = send(method, url, headers, body, API_TIMEOUT_SECONDS)
            if not raw or not raw.strip():
                return None
            return json.loads(raw.decode("utf-8"))
        except _HttpStatusError as err:
            if allow_404 and err.status == 404:
                return None
            if err.status in {429, 500, 502, 503, 504} and attempt + 1 < MAX_ATTEMPTS:
                sleep_fn(retry_delay(err.retry_after, attempt))
                continue
            detail = _sanitize_error_text(err.detail, token=token)
            suffix = f": {detail}" if detail else ""
            raise PublishReleaseError(
                f"GitHub API {method} {url} failed with HTTP {err.status}{suffix}"
            ) from None
        except _TransportError as err:
            if attempt + 1 < MAX_ATTEMPTS:
                sleep_fn(retry_delay(None, attempt))
                continue
            reason = _sanitize_error_text(err.reason, token=token)
            raise PublishReleaseError(f"GitHub API {method} {url} failed: {reason}") from None
        except (UnicodeDecodeError, json.JSONDecodeError):
            raise PublishReleaseError(
                f"GitHub API {method} {url} returned invalid JSON."
            ) from None

    raise PublishReleaseError(f"GitHub API {method} {url} exhausted retries.")


def list_releases_for_tag(
    repo: str,
    tag: str,
    token: str,
    *,
    api_base: str = GITHUB_API_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> list[dict[str, Any]]:
    """List all GitHub releases (including drafts) matching `tag`."""
    matches: list[dict[str, Any]] = []
    for page in range(1, MAX_PAGES + 1):
        url = f"{api_base}/repos/{repo}/releases?per_page={PER_PAGE}&page={page}"
        items = _api_json(
            "GET",
            url,
            token=token,
            transport=transport,
            sleep_fn=sleep_fn,
        )
        if not isinstance(items, list):
            raise PublishReleaseError("Unexpected GitHub releases list response.")
        for entry in items:
            if isinstance(entry, dict) and entry.get("tag_name") == tag:
                matches.append(entry)
        if len(items) < PER_PAGE:
            break
    return matches


def resolve_or_create_release(
    *,
    repo: str,
    tag: str,
    name: str,
    prerelease: bool,
    generate_release_notes: bool,
    token: str,
    api_base: str = GITHUB_API_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> tuple[dict[str, Any], bool]:
    """Find an existing published/draft release for `tag` or create a new draft release."""
    matches = list_releases_for_tag(
        repo,
        tag,
        token,
        api_base=api_base,
        transport=transport,
        sleep_fn=sleep_fn,
    )
    published = [r for r in matches if not bool(r.get("draft"))]
    drafts = [r for r in matches if bool(r.get("draft"))]

    if published:
        target = min(published, key=lambda r: int(r["id"]))
        release_id = int(target["id"])
        updated = _api_json(
            "PATCH",
            f"{api_base}/repos/{repo}/releases/{release_id}",
            token=token,
            payload={"name": name, "prerelease": prerelease},
            transport=transport,
            sleep_fn=sleep_fn,
        )
        if not isinstance(updated, dict):
            raise PublishReleaseError("Unexpected response updating published GitHub release.")
        return updated, False

    if drafts:
        target = min(drafts, key=lambda r: int(r["id"]))
        release_id = int(target["id"])
        updated = _api_json(
            "PATCH",
            f"{api_base}/repos/{repo}/releases/{release_id}",
            token=token,
            payload={
                "tag_name": tag,
                "name": name,
                "draft": True,
                "prerelease": prerelease,
            },
            transport=transport,
            sleep_fn=sleep_fn,
        )
        if not isinstance(updated, dict):
            raise PublishReleaseError("Unexpected response updating draft GitHub release.")
        return updated, True

    created = _api_json(
        "POST",
        f"{api_base}/repos/{repo}/releases",
        token=token,
        payload={
            "tag_name": tag,
            "name": name,
            "draft": True,
            "prerelease": prerelease,
            "generate_release_notes": generate_release_notes,
        },
        transport=transport,
        sleep_fn=sleep_fn,
    )
    if not isinstance(created, dict):
        raise PublishReleaseError("Unexpected response creating draft GitHub release.")
    return created, True


def list_assets(
    repo: str,
    release_id: int,
    token: str,
    *,
    api_base: str = GITHUB_API_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> list[dict[str, Any]]:
    """List all assets currently attached to `release_id`."""
    assets: list[dict[str, Any]] = []
    for page in range(1, MAX_PAGES + 1):
        url = f"{api_base}/repos/{repo}/releases/{release_id}/assets?per_page={PER_PAGE}&page={page}"
        items = _api_json(
            "GET",
            url,
            token=token,
            transport=transport,
            sleep_fn=sleep_fn,
        )
        if not isinstance(items, list):
            raise PublishReleaseError("Unexpected GitHub release assets response.")
        for entry in items:
            if isinstance(entry, dict):
                assets.append(entry)
        if len(items) < PER_PAGE:
            break
    return assets


def _collect_asset_files(assets_dir: Path) -> list[Path]:
    if not assets_dir.is_dir():
        raise PublishReleaseError(f"Assets directory does not exist: {assets_dir}")
    files = sorted(
        (entry for entry in assets_dir.iterdir() if entry.is_file()),
        key=lambda p: p.name,
    )
    if not files:
        raise PublishReleaseError(f"No release asset files found in {assets_dir}")
    for path in files:
        if (
            not path.name
            or any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in path.name)
            or "/" in path.name
            or "\\" in path.name
        ):
            raise PublishReleaseError(f"Invalid asset filename: {path.name!r}")
    return files


def upload_release_assets(
    *,
    repo: str,
    release_id: int,
    assets_dir: Path,
    token: str,
    api_base: str = GITHUB_API_URL,
    uploads_base: str = GITHUB_UPLOADS_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> list[dict[str, Any]]:
    """Upload all regular files in `assets_dir`, replacing any existing asset with the same name."""
    send = transport or _default_transport
    files = _collect_asset_files(assets_dir)
    existing = list_assets(
        repo,
        release_id,
        token,
        api_base=api_base,
        transport=transport,
        sleep_fn=sleep_fn,
    )
    uploaded_results: list[dict[str, Any]] = []

    for file_path in files:
        payload = file_path.read_bytes()
        ctype = mimetypes.guess_type(file_path.name)[0] or "application/octet-stream"
        upload_url = (
            f"{uploads_base}/repos/{repo}/releases/{release_id}/assets"
            f"?name={quote(file_path.name, safe='')}"
        )
        headers = _build_headers(
            token,
            content_type=ctype,
            content_length=len(payload),
        )

        for attempt in range(MAX_ATTEMPTS):
            for asset in existing:
                if asset.get("name") == file_path.name and asset.get("id") is not None:
                    asset_id = int(asset["id"])
                    _api_json(
                        "DELETE",
                        f"{api_base}/repos/{repo}/releases/assets/{asset_id}",
                        token=token,
                        transport=transport,
                        sleep_fn=sleep_fn,
                        allow_404=True,
                    )

            try:
                _status, _resp_headers, raw = send(
                    "POST", upload_url, headers, payload, UPLOAD_TIMEOUT_SECONDS
                )
                parsed = json.loads(raw.decode("utf-8")) if raw else {}
                if not isinstance(parsed, dict):
                    raise PublishReleaseError(
                        f"Unexpected upload response for asset {file_path.name}."
                    )
                uploaded_results.append(parsed)
                existing = [a for a in existing if a.get("name") != file_path.name]
                break
            except _HttpStatusError as err:
                if (
                    err.status in {422, 429, 500, 502, 503, 504}
                    and attempt + 1 < MAX_ATTEMPTS
                ):
                    sleep_fn(retry_delay(err.retry_after, attempt))
                    existing = list_assets(
                        repo,
                        release_id,
                        token,
                        api_base=api_base,
                        transport=transport,
                        sleep_fn=sleep_fn,
                    )
                    continue
                detail = _sanitize_error_text(err.detail, token=token)
                suffix = f": {detail}" if detail else ""
                raise PublishReleaseError(
                    f"Uploading asset {file_path.name} failed with HTTP {err.status}{suffix}"
                ) from None
            except _TransportError as err:
                if attempt + 1 < MAX_ATTEMPTS:
                    sleep_fn(retry_delay(None, attempt))
                    existing = list_assets(
                        repo,
                        release_id,
                        token,
                        api_base=api_base,
                        transport=transport,
                        sleep_fn=sleep_fn,
                    )
                    continue
                reason = _sanitize_error_text(err.reason, token=token)
                raise PublishReleaseError(
                    f"Uploading asset {file_path.name} failed: {reason}"
                ) from None
            except (UnicodeDecodeError, json.JSONDecodeError):
                raise PublishReleaseError(
                    f"Uploading asset {file_path.name} returned invalid JSON."
                ) from None

    return uploaded_results


def finalize_release(
    *,
    repo: str,
    release_id: int,
    tag: str,
    name: str,
    prerelease: bool,
    token: str,
    api_base: str = GITHUB_API_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> dict[str, Any]:
    """Publish a draft release (`draft=false`) without altering its existing body."""
    finalized = _api_json(
        "PATCH",
        f"{api_base}/repos/{repo}/releases/{release_id}",
        token=token,
        payload={
            "tag_name": tag,
            "name": name,
            "draft": False,
            "prerelease": prerelease,
        },
        transport=transport,
        sleep_fn=sleep_fn,
    )
    if not isinstance(finalized, dict):
        raise PublishReleaseError("Unexpected response finalizing GitHub release.")
    return finalized


def publish_release(
    *,
    repo: str,
    tag: str,
    name: str,
    assets_dir: Path,
    prerelease: bool,
    generate_release_notes: bool,
    token: str,
    api_base: str = GITHUB_API_URL,
    uploads_base: str = GITHUB_UPLOADS_URL,
    transport: TransportFn | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
) -> dict[str, Any]:
    """Resolve/create release, upload assets, and publish draft if needed."""
    clean_repo = validate_repository(repo)
    clean_tag = validate_tag(tag)
    clean_name = validate_name(name)
    clean_token = resolve_token(token)

    release_obj, needs_finalize = resolve_or_create_release(
        repo=clean_repo,
        tag=clean_tag,
        name=clean_name,
        prerelease=prerelease,
        generate_release_notes=generate_release_notes,
        token=clean_token,
        api_base=api_base,
        transport=transport,
        sleep_fn=sleep_fn,
    )
    if release_obj.get("id") is None:
        raise PublishReleaseError("GitHub release response is missing `id`.")
    release_id = int(release_obj["id"])

    upload_release_assets(
        repo=clean_repo,
        release_id=release_id,
        assets_dir=assets_dir,
        token=clean_token,
        api_base=api_base,
        uploads_base=uploads_base,
        transport=transport,
        sleep_fn=sleep_fn,
    )

    if needs_finalize:
        release_obj = finalize_release(
            repo=clean_repo,
            release_id=release_id,
            tag=clean_tag,
            name=clean_name,
            prerelease=prerelease,
            token=clean_token,
            api_base=api_base,
            transport=transport,
            sleep_fn=sleep_fn,
        )

    final_id = release_obj.get("id")
    html_url = release_obj.get("html_url")
    if final_id is None or not isinstance(html_url, str) or not html_url.strip():
        raise PublishReleaseError("GitHub release response is missing `id` or `html_url`.")
    return {"id": int(final_id), "html_url": html_url.strip()}


def write_github_output(release_id: int, html_url: str) -> None:
    out_path = os.environ.get("GITHUB_OUTPUT", "")
    if not out_path:
        return
    clean_id = str(release_id)
    clean_url = html_url.strip()
    if any(ch in clean_url for ch in ("\r", "\n")) or not clean_url:
        raise PublishReleaseError("Invalid html_url for GITHUB_OUTPUT.")
    lines = [f"id={clean_id}\n", f"url={clean_url}\n"]
    with Path(out_path).open("a", encoding="utf-8") as fh:
        fh.writelines(lines)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Publish or update a GitHub Release deterministically."
    )
    parser.add_argument(
        "--repo",
        default=os.environ.get("GITHUB_REPOSITORY", ""),
        help="Repository in owner/name form (defaults to GITHUB_REPOSITORY).",
    )
    parser.add_argument("--tag", required=True, help="Release Git tag (e.g. v0.12.0-rc.1).")
    parser.add_argument("--name", required=True, help="GitHub Release display title.")
    parser.add_argument(
        "--assets-dir",
        required=True,
        help="Directory containing release files to upload.",
    )
    parser.add_argument(
        "--prerelease",
        default="false",
        help="Whether this release is a GitHub pre-release (true/false).",
    )
    parser.add_argument(
        "--generate-release-notes",
        default="false",
        help="Auto-generate release notes when creating a new release (true/false).",
    )
    parser.add_argument(
        "--github-output",
        action="store_true",
        help="Write `id` and `url` outputs to GITHUB_OUTPUT.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        token = resolve_token()
        prerelease = parse_bool_flag(args.prerelease, flag_name="--prerelease")
        gen_notes = parse_bool_flag(
            args.generate_release_notes, flag_name="--generate-release-notes"
        )
        result = publish_release(
            repo=args.repo,
            tag=args.tag,
            name=args.name,
            assets_dir=Path(args.assets_dir),
            prerelease=prerelease,
            generate_release_notes=gen_notes,
            token=token,
        )
        if args.github_output:
            write_github_output(result["id"], result["html_url"])
        print(f"Published GitHub Release {result['id']}: {result['html_url']}")
        return 0
    except (OSError, PublishReleaseError) as exc:
        print(f"Release publish failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

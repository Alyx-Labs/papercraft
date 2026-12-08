#!/usr/bin/env python3
"""Create GitHub-verified commits via the GraphQL `createCommitOnBranch` mutation."""

from __future__ import annotations

import argparse
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

sys.dont_write_bytecode = True

GITHUB_GRAPHQL_URL = "https://api.github.com/graphql"
MAX_ATTEMPTS = 4
REQUEST_TIMEOUT_SECONDS = 30
GIT_TIMEOUT_SECONDS = 20
MAX_RESPONSE_BYTES = 1_000_000
MAX_FILE_BYTES = 10 * 1024 * 1024
MAX_TOTAL_BYTES = 50 * 1024 * 1024
MAX_HEADLINE_LEN = 500

REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
OID_RE = re.compile(r"^[0-9a-fA-F]{40}$")

CREATE_COMMIT_MUTATION = """
mutation ($input: CreateCommitOnBranchInput!) {
  createCommitOnBranch(input: $input) {
    commit {
      oid
      url
    }
  }
}
""".strip()


class VerifiedCommitError(RuntimeError):
    """Error safe to emit in CI logs without leaking credentials."""


def validate_repository(repo: str) -> str:
    clean = repo.strip()
    if not REPO_RE.fullmatch(clean):
        raise VerifiedCommitError(f"Invalid repository format: {repo!r}")
    return clean


def validate_branch(branch: str) -> str:
    clean = branch.strip()
    if (
        not clean
        or any(ord(ch) < 0x20 or ord(ch) == 0x7F or ch.isspace() for ch in clean)
        or ".." in clean
        or "@{" in clean
        or clean.startswith("/")
        or clean.endswith(("/", ".", ".lock"))
    ):
        raise VerifiedCommitError(f"Invalid branch name: {branch!r}")
    if clean.startswith("refs/heads/"):
        clean = clean[len("refs/heads/") :]
    return clean


def validate_oid(oid: str) -> str:
    clean = oid.strip()
    if not OID_RE.fullmatch(clean):
        raise VerifiedCommitError(f"Invalid Git commit OID: {oid!r}")
    return clean.lower()


def validate_message(headline: str, body: str | None = None) -> dict[str, str]:
    clean_headline = headline.strip()
    if not clean_headline or "\n" in clean_headline or "\r" in clean_headline:
        raise VerifiedCommitError("Commit headline must be a single non-empty line.")
    if len(clean_headline) > MAX_HEADLINE_LEN:
        raise VerifiedCommitError(
            f"Commit headline exceeds {MAX_HEADLINE_LEN} characters."
        )
    message: dict[str, str] = {"headline": clean_headline}
    if body is not None and body.strip():
        message["body"] = body.strip()
    return message


def normalize_repo_relpath(raw_path: str, repo_dir: Path) -> str:
    if not raw_path or "\x00" in raw_path or "\n" in raw_path or "\r" in raw_path:
        raise VerifiedCommitError(f"Invalid file path: {raw_path!r}")
    candidate = Path(raw_path)
    if candidate.is_absolute():
        raise VerifiedCommitError(f"File path must be repository-relative: {raw_path!r}")
    parts = Path(raw_path.replace("\\", "/")).parts
    if ".." in parts:
        raise VerifiedCommitError(f"Parent traversal not allowed in path: {raw_path!r}")
    resolved_root = repo_dir.resolve()
    resolved_target = (resolved_root / candidate).resolve(strict=False)
    try:
        resolved_target.relative_to(resolved_root)
    except ValueError:
        raise VerifiedCommitError(
            f"Path escapes repository root: {raw_path!r}"
        ) from None
    return "/".join(parts)


def _run_git_bytes(args: list[str], *, repo_dir: Path) -> bytes:
    proc = subprocess.run(
        ["git", "-C", str(repo_dir), *args],
        capture_output=True,
        timeout=GIT_TIMEOUT_SECONDS,
        check=False,
    )
    if proc.returncode != 0:
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        raise VerifiedCommitError(f"git {' '.join(args)} failed: {err}")
    return proc.stdout


def collect_git_changes(repo_dir: Path) -> tuple[list[str], list[str]]:
    """Collect modified/added and deleted repository-relative paths against HEAD."""
    diff_raw = _run_git_bytes(
        ["diff", "--name-status", "--no-renames", "-z", "HEAD"], repo_dir=repo_dir
    )
    additions: list[str] = []
    deletions: list[str] = []

    tokens = [tok for tok in diff_raw.split(b"\x00") if tok]
    idx = 0
    while idx < len(tokens):
        status = tokens[idx].decode("utf-8", errors="replace")
        if idx + 1 >= len(tokens):
            raise VerifiedCommitError("Malformed git diff --name-status output.")
        rel_path = tokens[idx + 1].decode("utf-8", errors="surrogateescape")
        norm = normalize_repo_relpath(rel_path, repo_dir)
        code = status[:1]
        if code == "D":
            deletions.append(norm)
        elif code in {"A", "M", "T"}:
            additions.append(norm)
        else:
            raise VerifiedCommitError(f"Unsupported git change status {status!r} for {norm}")
        idx += 2

    untracked_raw = _run_git_bytes(
        ["ls-files", "--others", "--exclude-standard", "-z"], repo_dir=repo_dir
    )
    for raw in untracked_raw.split(b"\x00"):
        if not raw:
            continue
        rel_path = raw.decode("utf-8", errors="surrogateescape")
        norm = normalize_repo_relpath(rel_path, repo_dir)
        if norm not in additions and norm not in deletions:
            additions.append(norm)

    return sorted(set(additions)), sorted(set(deletions))


def build_file_changes(
    repo_dir: Path, addition_paths: list[str], deletion_paths: list[str]
) -> dict[str, list[dict[str, str]]]:
    """Read additions as base64 and deletions as paths within bounded limits."""
    additions: list[dict[str, str]] = []
    deletions: list[dict[str, str]] = []
    total_bytes = 0

    for raw_path in addition_paths:
        rel = normalize_repo_relpath(raw_path, repo_dir)
        full = repo_dir / rel
        if full.is_symlink():
            raise VerifiedCommitError(
                f"Symlink changes are not supported by createCommitOnBranch: {rel}"
            )
        if not full.is_file():
            raise VerifiedCommitError(f"Expected regular file for addition: {rel}")
        size = full.stat().st_size
        if size > MAX_FILE_BYTES:
            raise VerifiedCommitError(
                f"File {rel} exceeds per-file size limit ({size} > {MAX_FILE_BYTES} bytes)."
            )
        total_bytes += size
        if total_bytes > MAX_TOTAL_BYTES:
            raise VerifiedCommitError(
                f"Total commit payload exceeds {MAX_TOTAL_BYTES} bytes."
            )
        encoded = base64.b64encode(full.read_bytes()).decode("ascii")
        additions.append({"path": rel, "contents": encoded})

    for raw_path in deletion_paths:
        rel = normalize_repo_relpath(raw_path, repo_dir)
        deletions.append({"path": rel})

    changes: dict[str, list[dict[str, str]]] = {}
    if additions:
        changes["additions"] = additions
    if deletions:
        changes["deletions"] = deletions
    return changes


def retry_delay(retry_after: str | None, attempt: int) -> float:
    if retry_after:
        try:
            return min(max(float(retry_after), 0.0), 30.0)
        except ValueError:
            pass
    return float(min(2**attempt, 15))


def graphql_request(
    *, token: str, query: str, variables: dict[str, Any], graphql_url: str = GITHUB_GRAPHQL_URL
) -> dict[str, Any]:
    body = json.dumps(
        {"query": query, "variables": variables},
        ensure_ascii=False,
        separators=(",", ":"),
    ).encode("utf-8")
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token}",
        "Content-Type": "application/json; charset=utf-8",
        "User-Agent": "PaperCraft-Release-Automation",
        "X-GitHub-Api-Version": "2022-11-28",
    }

    for attempt in range(MAX_ATTEMPTS):
        req = Request(graphql_url, data=body, headers=headers, method="POST")
        try:
            with urlopen(req, timeout=REQUEST_TIMEOUT_SECONDS) as resp:
                raw = resp.read(MAX_RESPONSE_BYTES + 1)
                if len(raw) > MAX_RESPONSE_BYTES:
                    raise VerifiedCommitError("GitHub GraphQL response exceeded size limit.")
                parsed = json.loads(raw.decode("utf-8"))
                if not isinstance(parsed, dict):
                    raise VerifiedCommitError("Unexpected GitHub GraphQL response type.")
                errors = parsed.get("errors")
                if errors:
                    messages = []
                    if isinstance(errors, list):
                        for item in errors[:5]:
                            if isinstance(item, dict) and isinstance(item.get("message"), str):
                                messages.append(item["message"].replace("\r", " ").replace("\n", " "))
                    detail = "; ".join(messages) or "unknown GraphQL error"
                    raise VerifiedCommitError(f"GitHub GraphQL error: {detail[:400]}")
                return parsed
        except HTTPError as err:
            status = err.code
            retry_after = err.headers.get("Retry-After")
            err.close()
            if status in {429, 500, 502, 503, 504} and attempt + 1 < MAX_ATTEMPTS:
                time.sleep(retry_delay(retry_after, attempt))
                continue
            raise VerifiedCommitError(
                f"GitHub GraphQL request failed with HTTP {status}."
            ) from None
        except URLError as err:
            if attempt + 1 < MAX_ATTEMPTS:
                time.sleep(retry_delay(None, attempt))
                continue
            reason = str(err.reason).replace("\r", " ").replace("\n", " ")[:200]
            raise VerifiedCommitError(f"GitHub GraphQL request failed: {reason}") from None
        except (UnicodeDecodeError, json.JSONDecodeError):
            raise VerifiedCommitError("GitHub GraphQL returned invalid JSON.") from None

    raise VerifiedCommitError("GitHub GraphQL request exhausted retries.")


def create_verified_commit(
    *,
    repository: str,
    branch: str,
    expected_head_oid: str,
    headline: str,
    body: str | None,
    token: str,
    repo_dir: Path,
    addition_paths: list[str],
    deletion_paths: list[str],
    graphql_url: str = GITHUB_GRAPHQL_URL,
) -> dict[str, Any]:
    """Commit file additions/deletions via GitHub GraphQL so GitHub signs it."""
    if not token.strip():
        raise VerifiedCommitError("GH_TOKEN is required to create a verified commit.")
    repo = validate_repository(repository)
    target_branch = validate_branch(branch)
    head_oid = validate_oid(expected_head_oid)
    message = validate_message(headline, body)
    file_changes = build_file_changes(repo_dir, addition_paths, deletion_paths)
    if not file_changes:
        return {"changed": False, "oid": head_oid, "url": ""}

    variables = {
        "input": {
            "branch": {
                "repositoryNameWithOwner": repo,
                "branchName": target_branch,
            },
            "message": message,
            "fileChanges": file_changes,
            "expectedHeadOid": head_oid,
        }
    }
    response = graphql_request(
        token=token.strip(),
        query=CREATE_COMMIT_MUTATION,
        variables=variables,
        graphql_url=graphql_url,
    )
    commit_data = (
        response.get("data", {}).get("createCommitOnBranch", {}).get("commit")
    )
    if not isinstance(commit_data, dict) or not isinstance(commit_data.get("oid"), str):
        raise VerifiedCommitError("GitHub GraphQL response did not include commit OID.")
    return {
        "changed": True,
        "oid": commit_data["oid"],
        "url": commit_data.get("url", ""),
    }


def _write_github_output(result: dict[str, Any]) -> None:
    out_path = os.environ.get("GITHUB_OUTPUT", "")
    if not out_path:
        return
    oid = str(result.get("oid", ""))
    url = str(result.get("url", ""))
    changed = "true" if result.get("changed") else "false"
    for val in (oid, url):
        if "\n" in val or "\r" in val:
            raise VerifiedCommitError("Refusing to write multiline value to GITHUB_OUTPUT.")
    with Path(out_path).open("a", encoding="utf-8") as fh:
        fh.write(f"changed={changed}\n")
        fh.write(f"commit_oid={oid}\n")
        fh.write(f"commit_url={url}\n")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Create a GitHub-verified commit using GraphQL createCommitOnBranch."
    )
    parser.add_argument(
        "--repository",
        default=os.environ.get("GITHUB_REPOSITORY", ""),
        help="GitHub repository in owner/repo format.",
    )
    parser.add_argument(
        "--branch",
        required=True,
        help="Target branch name without refs/heads/.",
    )
    parser.add_argument(
        "--expected-head-oid",
        default="",
        help="Expected 40-char commit SHA at branch tip (defaults to local git HEAD).",
    )
    parser.add_argument("--headline", required=True, help="Single-line commit title.")
    parser.add_argument("--body", default="", help="Optional commit body.")
    parser.add_argument("--repo-dir", default=".", help="Path to git repository root.")
    parser.add_argument(
        "--from-git",
        action="store_true",
        help="Collect modified, untracked, and deleted files from git working tree vs HEAD.",
    )
    parser.add_argument(
        "--add",
        action="append",
        default=[],
        help="Explicit repository-relative file path to add or update (repeatable).",
    )
    parser.add_argument(
        "--delete",
        action="append",
        default=[],
        help="Explicit repository-relative file path to delete (repeatable).",
    )
    parser.add_argument(
        "--fail-if-empty",
        action="store_true",
        help="Exit non-zero if there are no changes to commit.",
    )
    parser.add_argument(
        "--github-output",
        action="store_true",
        help="Write changed, commit_oid, and commit_url to GITHUB_OUTPUT.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_args(argv)
        repo_dir = Path(args.repo_dir).resolve()
        token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or ""
        head_oid = args.expected_head_oid.strip()
        if not head_oid:
            head_oid = _run_git_bytes(["rev-parse", "HEAD"], repo_dir=repo_dir).decode(
                "utf-8"
            ).strip()

        additions = list(args.add)
        deletions = list(args.delete)
        if args.from_git:
            git_adds, git_dels = collect_git_changes(repo_dir)
            additions.extend(git_adds)
            deletions.extend(git_dels)

        additions = sorted(set(additions))
        deletions = sorted(set(deletions) - set(additions))

        if not additions and not deletions:
            empty_result = {"changed": False, "oid": validate_oid(head_oid), "url": ""}
            if args.github_output:
                _write_github_output(empty_result)
            if args.fail_if_empty:
                raise VerifiedCommitError("No repository changes to commit.")
            print("No changes to commit.")
            return 0

        result = create_verified_commit(
            repository=args.repository,
            branch=args.branch,
            expected_head_oid=head_oid,
            headline=args.headline,
            body=args.body,
            token=token,
            repo_dir=repo_dir,
            addition_paths=additions,
            deletion_paths=deletions,
        )
        if args.github_output:
            _write_github_output(result)
        print(
            f"Created GitHub-verified commit {result['oid']} on {args.branch}"
            + (f" ({result['url']})" if result.get("url") else "")
        )
        return 0
    except (VerifiedCommitError, OSError, ValueError) as exc:
        print(f"Verified commit failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

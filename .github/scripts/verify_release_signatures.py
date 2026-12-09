#!/usr/bin/env python3
"""Check GitHub signature verification for a release tag and its commit."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from typing import Any

sys.dont_write_bytecode = True

TAG_RE = re.compile(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
GH_TIMEOUT_SECONDS = 30


class SignatureCheckError(RuntimeError):
    """Error safe to print without leaking credentials."""


def validate_tag(tag: str) -> str:
    clean = tag.strip()
    if not TAG_RE.fullmatch(clean):
        raise SignatureCheckError(f"Invalid release tag: {tag!r}")
    return clean


def validate_repo(repo: str) -> str:
    clean = repo.strip()
    if not REPO_RE.fullmatch(clean):
        raise SignatureCheckError(
            f"Invalid repository {repo!r}; pass --repo owner/name or set GITHUB_REPOSITORY."
        )
    return clean


def gh_api(path: str) -> dict[str, Any]:
    try:
        proc = subprocess.run(
            ["gh", "api", path],
            capture_output=True,
            text=True,
            check=False,
            timeout=GH_TIMEOUT_SECONDS,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise SignatureCheckError(f"Unable to run gh api {path}: {exc}") from exc
    if proc.returncode != 0:
        message = proc.stderr.strip() or f"gh api {path} failed"
        raise SignatureCheckError(message)
    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise SignatureCheckError(f"Invalid JSON from gh api {path}: {exc}") from exc
    if not isinstance(payload, dict):
        raise SignatureCheckError(f"Unexpected response from gh api {path}")
    return payload


def verification_summary(verification: Any) -> tuple[bool, str]:
    if not isinstance(verification, dict):
        return False, "missing verification data"
    verified = verification.get("verified") is True
    reason = str(verification.get("reason") or "unknown")
    return verified, reason


def check_release(repo: str, tag: str) -> dict[str, Any]:
    ref = gh_api(f"repos/{repo}/git/ref/tags/{tag}")
    obj = ref.get("object")
    if not isinstance(obj, dict):
        raise SignatureCheckError(f"Tag {tag} has no object data")
    object_type = str(obj.get("type") or "")
    object_sha = str(obj.get("sha") or "")
    if not object_sha:
        raise SignatureCheckError(f"Tag {tag} has no object SHA")

    target_sha = object_sha
    if object_type == "tag":
        tag_object = gh_api(f"repos/{repo}/git/tags/{object_sha}")
        target = tag_object.get("object")
        if isinstance(target, dict):
            target_sha = str(target.get("sha") or object_sha)
        tag_verified, tag_reason = verification_summary(tag_object.get("verification"))
    else:
        tag_verified, tag_reason = False, "lightweight tag (no tag object signature)"

    commit = gh_api(f"repos/{repo}/commits/{target_sha}")
    commit_data = commit.get("commit")
    commit_verification = commit_data.get("verification") if isinstance(commit_data, dict) else None
    commit_verified, commit_reason = verification_summary(commit_verification)

    return {
        "tag": tag,
        "object_type": object_type,
        "target_sha": target_sha,
        "commit_verified": commit_verified,
        "commit_reason": commit_reason,
        "tag_verified": tag_verified,
        "tag_reason": tag_reason,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Check GitHub signature verification for a release tag and commit.",
    )
    parser.add_argument("--tag", required=True, help="Release tag, for example v0.10.0-rc.3.")
    parser.add_argument(
        "--repo",
        default=os.environ.get("GITHUB_REPOSITORY", ""),
        help="Repository in owner/name form (defaults to GITHUB_REPOSITORY).",
    )
    parser.add_argument(
        "--require-verified",
        action="store_true",
        help="Exit with status 1 unless the commit and annotated tag are verified.",
    )
    args = parser.parse_args(argv)

    try:
        repo = validate_repo(args.repo)
        tag = validate_tag(args.tag)
        result = check_release(repo, tag)
    except SignatureCheckError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    print(f"Repository: {repo}")
    print(f"Release tag: {result['tag']}")
    print(f"Tag object: {result['object_type']} -> {result['target_sha']}")
    print(
        "Commit verification: "
        f"{result['commit_verified']} ({result['commit_reason']})"
    )
    if result["object_type"] == "tag":
        print(
            f"Tag verification: {result['tag_verified']} ({result['tag_reason']})"
        )
    else:
        print("Tag verification: lightweight tag; commit verification is authoritative")

    if args.require_verified:
        tag_ok = result["tag_verified"] if result["object_type"] == "tag" else True
        if not result["commit_verified"] or not tag_ok:
            print("error: release is not fully verified", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

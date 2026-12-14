import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("publish_github_release.py")
spec = importlib.util.spec_from_file_location("publish_github_release", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class FakeGitHubServer:
    def __init__(self, releases=None, assets=None, fail_first_upload=None):
        self.releases = list(releases or [])
        self.assets = {int(k): list(v) for k, v in (assets or {}).items()}
        self.calls = []
        self.next_id = 5000
        self.next_asset_id = 9000
        self.fail_first_upload = dict(fail_first_upload or {})

    def transport(self, method, url, headers, body, timeout):
        payload = None
        if body is not None and headers.get("Content-Type", "").startswith("application/json"):
            payload = json.loads(body.decode("utf-8"))
        self.calls.append((method, url, headers, payload, body))

        if method == "GET" and "/releases?" in url:
            if "page=1" in url:
                return 200, {}, json.dumps(self.releases).encode("utf-8")
            return 200, {}, b"[]"

        if method == "GET" and "/assets?" in url:
            rid = int(url.split("/releases/")[1].split("/assets")[0])
            items = self.assets.get(rid, [])
            if "page=1" in url:
                return 200, {}, json.dumps(items).encode("utf-8")
            return 200, {}, b"[]"

        if method == "POST" and url.endswith("/releases"):
            self.next_id += 1
            rid = self.next_id
            rel = {
                "id": rid,
                "tag_name": payload["tag_name"],
                "name": payload["name"],
                "draft": payload["draft"],
                "prerelease": payload["prerelease"],
                "html_url": f"https://github.com/Alyx-Labs/papercraft/releases/tag/{payload['tag_name']}",
            }
            self.releases.append(rel)
            self.assets.setdefault(rid, [])
            return 201, {}, json.dumps(rel).encode("utf-8")

        if method == "PATCH" and "/releases/" in url:
            rid = int(url.rsplit("/", 1)[-1])
            for rel in self.releases:
                if int(rel["id"]) == rid:
                    rel.update(payload)
                    rel.setdefault(
                        "html_url",
                        f"https://github.com/Alyx-Labs/papercraft/releases/tag/{rel['tag_name']}",
                    )
                    return 200, {}, json.dumps(rel).encode("utf-8")
            raise module._HttpStatusError(404, "not found")

        if method == "DELETE" and "/releases/assets/" in url:
            aid = int(url.rsplit("/", 1)[-1])
            for rid, items in self.assets.items():
                for idx, item in enumerate(items):
                    if int(item["id"]) == aid:
                        items.pop(idx)
                        return 204, {}, b""
            raise module._HttpStatusError(404, "not found")

        if method == "POST" and "uploads.github.com" in url:
            rid = int(url.split("/releases/")[1].split("/assets")[0])
            name = url.split("name=")[1]
            if name in self.fail_first_upload:
                status = self.fail_first_upload.pop(name)
                if status == 422:
                    self.next_asset_id += 1
                    self.assets.setdefault(rid, []).append(
                        {"id": self.next_asset_id, "name": name, "state": "starter"}
                    )
                raise module._HttpStatusError(status, f"simulated upload error for {name}")
            self.next_asset_id += 1
            asset = {
                "id": self.next_asset_id,
                "name": name,
                "size": len(body or b""),
            }
            self.assets.setdefault(rid, []).append(asset)
            return 201, {}, json.dumps(asset).encode("utf-8")

        raise AssertionError(f"Unhandled mock request: {method} {url}")


class PublishGitHubReleaseTests(unittest.TestCase):
    def test_existing_draft_prerelease_reused_without_duplicate_creation(self):
        existing_draft = {
            "id": 481953510,
            "tag_name": "v0.12.0-rc.1",
            "name": "PaperCraft v0.12.0-rc.1",
            "draft": True,
            "prerelease": True,
            "body": "Custom release notes",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/untagged-draft",
        }
        server = FakeGitHubServer(releases=[existing_draft])

        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp) / "assets"
            assets_dir.mkdir()
            (assets_dir / "latest.json").write_text("{}", encoding="utf-8")
            (assets_dir / "papercraft.exe").write_bytes(b"MZ")

            res = module.publish_release(
                repo="Alyx-Labs/papercraft",
                tag="v0.12.0-rc.1",
                name="PaperCraft v0.12.0-rc.1",
                assets_dir=assets_dir,
                prerelease=True,
                generate_release_notes=False,
                token="secret-token",
                transport=server.transport,
                sleep_fn=lambda _s: None,
            )

        self.assertEqual(res["id"], 481953510)
        self.assertEqual(len(server.releases), 1)
        self.assertFalse(server.releases[0]["draft"])
        self.assertTrue(server.releases[0]["prerelease"])
        self.assertEqual(server.releases[0]["body"], "Custom release notes")
        self.assertEqual(
            [a["name"] for a in server.assets[481953510]],
            ["latest.json", "papercraft.exe"],
        )
        # Never calls POST /releases when a draft already exists.
        post_releases = [
            c for c in server.calls if c[0] == "POST" and c[1].endswith("/releases")
        ]
        self.assertEqual(post_releases, [])
        # Never overwrites release body via PATCH.
        patch_calls = [c for c in server.calls if c[0] == "PATCH"]
        self.assertEqual(len(patch_calls), 2)
        self.assertNotIn("body", patch_calls[0][3])
        self.assertNotIn("body", patch_calls[1][3])
        self.assertTrue(patch_calls[0][3]["draft"])
        self.assertFalse(patch_calls[1][3]["draft"])

    def test_existing_draft_stable_reused_and_finalized_non_prerelease(self):
        existing_draft = {
            "id": 9001,
            "tag_name": "v0.12.0",
            "name": "Draft",
            "draft": True,
            "prerelease": True,
            "body": "Keep me",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.12.0",
        }
        server = FakeGitHubServer(releases=[existing_draft])

        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp)
            (assets_dir / "SHA256SUMS.txt").write_text("abc  file\n", encoding="utf-8")
            res = module.publish_release(
                repo="Alyx-Labs/papercraft",
                tag="v0.12.0",
                name="PaperCraft v0.12.0 Beta",
                assets_dir=assets_dir,
                prerelease=False,
                generate_release_notes=False,
                token="secret-token",
                transport=server.transport,
                sleep_fn=lambda _s: None,
            )

        self.assertEqual(res["id"], 9001)
        self.assertFalse(server.releases[0]["draft"])
        self.assertFalse(server.releases[0]["prerelease"])
        self.assertEqual(server.releases[0]["name"], "PaperCraft v0.12.0 Beta")
        self.assertEqual(server.releases[0]["body"], "Keep me")

    def test_creates_draft_then_uploads_then_publishes_when_none_exists(self):
        for prerelease in (True, False):
            server = FakeGitHubServer()
            with tempfile.TemporaryDirectory() as tmp:
                assets_dir = Path(tmp)
                (assets_dir / "SHA256SUMS.txt").write_text("abc\n", encoding="utf-8")
                res = module.publish_release(
                    repo="Alyx-Labs/papercraft",
                    tag="v0.12.0-rc.2" if prerelease else "v0.12.0",
                    name="PaperCraft Test",
                    assets_dir=assets_dir,
                    prerelease=prerelease,
                    generate_release_notes=True,
                    token="secret-token",
                    transport=server.transport,
                    sleep_fn=lambda _s: None,
                )
            self.assertEqual(len(server.releases), 1)
            self.assertEqual(res["id"], server.releases[0]["id"])
            self.assertFalse(server.releases[0]["draft"])
            self.assertEqual(server.releases[0]["prerelease"], prerelease)
            post_calls = [
                c for c in server.calls if c[0] == "POST" and c[1].endswith("/releases")
            ]
            self.assertEqual(len(post_calls), 1)
            self.assertTrue(post_calls[0][3]["draft"])
            self.assertTrue(post_calls[0][3]["generate_release_notes"])

    def test_existing_published_release_replaces_same_name_assets_without_redrafting(self):
        published = {
            "id": 777,
            "tag_name": "v0.12.0-rc.1",
            "name": "Old Title",
            "draft": False,
            "prerelease": True,
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.12.0-rc.1",
        }
        server = FakeGitHubServer(
            releases=[published],
            assets={777: [{"id": 101, "name": "latest.json"}]},
        )

        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp)
            (assets_dir / "latest.json").write_text('{"v":2}', encoding="utf-8")
            (assets_dir / "SHA256SUMS.txt").write_text("sum\n", encoding="utf-8")
            res = module.publish_release(
                repo="Alyx-Labs/papercraft",
                tag="v0.12.0-rc.1",
                name="PaperCraft v0.12.0-rc.1",
                assets_dir=assets_dir,
                prerelease=True,
                generate_release_notes=False,
                token="secret-token",
                transport=server.transport,
                sleep_fn=lambda _s: None,
            )

        self.assertEqual(res["id"], 777)
        delete_calls = [c for c in server.calls if c[0] == "DELETE"]
        self.assertEqual(len(delete_calls), 1)
        self.assertTrue(delete_calls[0][1].endswith("/releases/assets/101"))
        patch_calls = [c for c in server.calls if c[0] == "PATCH"]
        self.assertEqual(len(patch_calls), 1)
        self.assertNotIn("draft", patch_calls[0][3])
        self.assertEqual(
            sorted(a["name"] for a in server.assets[777]),
            ["SHA256SUMS.txt", "latest.json"],
        )

    def test_upload_retries_after_422_and_502_and_cleans_partial_asset(self):
        draft = {
            "id": 888,
            "tag_name": "v0.12.0-rc.1",
            "name": "PaperCraft v0.12.0-rc.1",
            "draft": True,
            "prerelease": True,
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.12.0-rc.1",
        }
        server = FakeGitHubServer(
            releases=[draft],
            fail_first_upload={"latest.json": 422, "SHA256SUMS.txt": 502},
        )
        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp)
            (assets_dir / "latest.json").write_text("{}", encoding="utf-8")
            (assets_dir / "SHA256SUMS.txt").write_text("sum\n", encoding="utf-8")
            module.publish_release(
                repo="Alyx-Labs/papercraft",
                tag="v0.12.0-rc.1",
                name="PaperCraft v0.12.0-rc.1",
                assets_dir=assets_dir,
                prerelease=True,
                generate_release_notes=False,
                token="secret-token",
                transport=server.transport,
                sleep_fn=lambda _s: None,
            )

        self.assertEqual(
            sorted(a["name"] for a in server.assets[888]),
            ["SHA256SUMS.txt", "latest.json"],
        )
        # Starter asset created on 422 must be deleted before retrying upload.
        delete_calls = [c for c in server.calls if c[0] == "DELETE"]
        self.assertEqual(len(delete_calls), 1)

    def test_errors_never_leak_token(self):
        token = "ghp_super_secret_token_value"

        def failing_transport(method, url, headers, body, timeout):
            raise module._HttpStatusError(500, f"bad token {token}")

        with tempfile.TemporaryDirectory() as tmp:
            assets_dir = Path(tmp)
            (assets_dir / "a.txt").write_text("x", encoding="utf-8")
            with self.assertRaises(module.PublishReleaseError) as ctx:
                module.publish_release(
                    repo="Alyx-Labs/papercraft",
                    tag="v0.12.0-rc.1",
                    name="PaperCraft v0.12.0-rc.1",
                    assets_dir=assets_dir,
                    prerelease=True,
                    generate_release_notes=False,
                    token=token,
                    transport=failing_transport,
                    sleep_fn=lambda _s: None,
                )
        self.assertNotIn(token, str(ctx.exception))
        self.assertIn("[REDACTED]", str(ctx.exception))

    def test_validation_and_github_output(self):
        for bad_repo in ("", "invalid", "a/b/c", "bad repo/name"):
            with self.assertRaises(module.PublishReleaseError):
                module.validate_repository(bad_repo)
        for bad_tag in ("", "0.12.0", "v0.12", "v0.12.0\nbad"):
            with self.assertRaises(module.PublishReleaseError):
                module.validate_tag(bad_tag)
        for bad_name in ("", "line1\nline2", "x" * 257):
            with self.assertRaises(module.PublishReleaseError):
                module.validate_name(bad_name)

        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "github_output.txt"
            with patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}, clear=False):
                module.write_github_output(
                    481953510,
                    "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.12.0-rc.1",
                )
            text = out_file.read_text(encoding="utf-8")
            self.assertIn("id=481953510\n", text)
            self.assertIn(
                "url=https://github.com/Alyx-Labs/papercraft/releases/tag/v0.12.0-rc.1\n",
                text,
            )


if __name__ == "__main__":
    unittest.main()

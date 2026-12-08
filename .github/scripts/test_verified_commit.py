import base64
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("github_verified_commit.py")
spec = importlib.util.spec_from_file_location("github_verified_commit", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class VerifiedCommitTests(unittest.TestCase):
    def test_validation_guards_reject_malformed_inputs(self):
        self.assertEqual(module.validate_repository("Alyx-Labs/papercraft"), "Alyx-Labs/papercraft")
        for bad_repo in ("", "only-owner", "a/b/c", "bad repo/name"):
            with self.assertRaises(module.VerifiedCommitError):
                module.validate_repository(bad_repo)

        self.assertEqual(module.validate_branch("refs/heads/main"), "main")
        for bad_branch in ("", "main..dev", "main@{0}", "/main", "main.lock", "bad branch"):
            with self.assertRaises(module.VerifiedCommitError):
                module.validate_branch(bad_branch)

        oid = "A" * 40
        self.assertEqual(module.validate_oid(oid), "a" * 40)
        for bad_oid in ("abc", "z" * 40, "a" * 39):
            with self.assertRaises(module.VerifiedCommitError):
                module.validate_oid(bad_oid)

        for bad_msg in ("", "line1\nline2", "line1\rline2", "x" * 501):
            with self.assertRaises(module.VerifiedCommitError):
                module.validate_message(bad_msg)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for bad_path in ("", "../secret.txt", "a/../b.txt", str(root / "abs.txt"), "bad\npath"):
                with self.assertRaises(module.VerifiedCommitError):
                    module.normalize_repo_relpath(bad_path, root)

    def test_collect_git_changes_handles_modified_added_deleted_and_untracked(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)

            def git(*args: str) -> None:
                subprocess.run(
                    ["git", "-C", str(repo), *args],
                    check=True,
                    capture_output=True,
                    text=True,
                )

            git("init")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.com")
            (repo / "keep.txt").write_text("v1\n", encoding="utf-8")
            (repo / "remove.txt").write_text("gone\n", encoding="utf-8")
            (repo / "sub").mkdir()
            (repo / "sub" / "nested.txt").write_text("old\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "initial")

            (repo / "keep.txt").write_text("v2\n", encoding="utf-8")
            (repo / "remove.txt").unlink()
            (repo / "sub" / "nested.txt").write_text("new\n", encoding="utf-8")
            (repo / "untracked.md").write_text("hello\n", encoding="utf-8")

            additions, deletions = module.collect_git_changes(repo)
            self.assertEqual(additions, ["keep.txt", "sub/nested.txt", "untracked.md"])
            self.assertEqual(deletions, ["remove.txt"])

    def test_create_verified_commit_sends_base64_graphql_payload_and_writes_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "Cargo.toml"
            target.write_bytes(b'[workspace.package]\nversion = "0.10.0"\n')
            gh_output = root / "github_output.txt"
            captured = []

            def fake_graphql(**kwargs):
                captured.append(kwargs)
                return {
                    "data": {
                        "createCommitOnBranch": {
                            "commit": {
                                "oid": "1" * 40,
                                "url": "https://github.com/Alyx-Labs/papercraft/commit/" + ("1" * 40),
                            }
                        }
                    }
                }

            with (
                patch.object(module, "graphql_request", side_effect=fake_graphql),
                patch.dict(
                    os.environ,
                    {"GITHUB_OUTPUT": str(gh_output)},
                    clear=False,
                ),
            ):
                res = module.create_verified_commit(
                    repository="Alyx-Labs/papercraft",
                    branch="main",
                    expected_head_oid="0" * 40,
                    headline="chore(release): prepare v0.10.0",
                    body="Automated release bump.",
                    token="secret-gh-token",
                    repo_dir=root,
                    addition_paths=["Cargo.toml"],
                    deletion_paths=["old.txt"],
                )
                module._write_github_output(res)

            self.assertTrue(res["changed"])
            self.assertEqual(res["oid"], "1" * 40)
            self.assertEqual(len(captured), 1)
            payload_input = captured[0]["variables"]["input"]
            self.assertEqual(
                payload_input["branch"],
                {"repositoryNameWithOwner": "Alyx-Labs/papercraft", "branchName": "main"},
            )
            self.assertEqual(payload_input["expectedHeadOid"], "0" * 40)
            self.assertEqual(
                payload_input["message"],
                {"headline": "chore(release): prepare v0.10.0", "body": "Automated release bump."},
            )
            self.assertEqual(
                payload_input["fileChanges"]["additions"],
                [
                    {
                        "path": "Cargo.toml",
                        "contents": base64.b64encode(
                            b'[workspace.package]\nversion = "0.10.0"\n'
                        ).decode("ascii"),
                    }
                ],
            )
            self.assertEqual(
                payload_input["fileChanges"]["deletions"],
                [{"path": "old.txt"}],
            )
            out_text = gh_output.read_text(encoding="utf-8")
            self.assertIn("changed=true\n", out_text)
            self.assertIn(f"commit_oid={'1' * 40}\n", out_text)

    def test_graphql_error_never_leaks_token(self):
        class FakeErrorResp:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self, _limit):
                return json.dumps({"errors": [{"message": "Expected head oid mismatch"}]}).encode("utf-8")

        with patch.object(module, "urlopen", return_value=FakeErrorResp()):
            with self.assertRaises(module.VerifiedCommitError) as ctx:
                module.graphql_request(
                    token="super-secret-token",
                    query=module.CREATE_COMMIT_MUTATION,
                    variables={},
                )
        self.assertIn("Expected head oid mismatch", str(ctx.exception))
        self.assertNotIn("super-secret-token", str(ctx.exception))

    def test_main_no_changes_exits_cleanly_unless_fail_if_empty(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "-C", str(repo), "init"], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(repo), "config", "user.name", "T"], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(repo), "config", "user.email", "t@e.com"], check=True, capture_output=True)
            (repo / "a.txt").write_text("ok\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(repo), "add", "a.txt"], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(repo), "commit", "-m", "init"], check=True, capture_output=True)

            with (
                patch.dict(os.environ, {"GH_TOKEN": "tok"}, clear=False),
                patch.object(sys, "stdout", new_callable=io.StringIO),
            ):
                rc_ok = module.main(
                    [
                        "--repository",
                        "Alyx-Labs/papercraft",
                        "--branch",
                        "main",
                        "--headline",
                        "chore: noop",
                        "--repo-dir",
                        str(repo),
                        "--from-git",
                    ]
                )
            self.assertEqual(rc_ok, 0)


if __name__ == "__main__":
    unittest.main()

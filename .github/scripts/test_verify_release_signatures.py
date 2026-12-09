import contextlib
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("verify_release_signatures.py")
spec = importlib.util.spec_from_file_location("verify_release_signatures", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class VerifyReleaseSignaturesTests(unittest.TestCase):
    def test_validation_guards_reject_malformed_inputs(self):
        self.assertEqual(module.validate_tag("v0.10.0-rc.3"), "v0.10.0-rc.3")
        for bad_tag in ("", "0.10.0", "v1.2", "v1.2.3/../../x", "v1.2.3 bad"):
            with self.assertRaises(module.SignatureCheckError):
                module.validate_tag(bad_tag)

        self.assertEqual(
            module.validate_repo("Alyx-Labs/papercraft"),
            "Alyx-Labs/papercraft",
        )
        for bad_repo in ("", "only-owner", "a/b/c", "bad repo/name"):
            with self.assertRaises(module.SignatureCheckError):
                module.validate_repo(bad_repo)

    def test_check_release_reports_verified_annotated_tag_and_commit(self):
        responses = {
            "repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0": {
                "object": {"type": "tag", "sha": "a" * 40},
            },
            "repos/Alyx-Labs/papercraft/git/tags/" + ("a" * 40): {
                "object": {"type": "commit", "sha": "b" * 40},
                "verification": {"verified": True, "reason": "valid"},
            },
            "repos/Alyx-Labs/papercraft/commits/" + ("b" * 40): {
                "commit": {
                    "verification": {"verified": True, "reason": "valid"},
                },
            },
        }

        def fake_gh_api(path: str):
            return responses[path]

        with patch.object(module, "gh_api", side_effect=fake_gh_api):
            result = module.check_release("Alyx-Labs/papercraft", "v0.10.0")

        self.assertEqual(result["object_type"], "tag")
        self.assertEqual(result["target_sha"], "b" * 40)
        self.assertTrue(result["commit_verified"])
        self.assertTrue(result["tag_verified"])

    def test_check_release_reports_unsigned_annotated_tag(self):
        responses = {
            "repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0": {
                "object": {"type": "tag", "sha": "a" * 40},
            },
            "repos/Alyx-Labs/papercraft/git/tags/" + ("a" * 40): {
                "object": {"type": "commit", "sha": "b" * 40},
                "verification": {"verified": False, "reason": "unsigned"},
            },
            "repos/Alyx-Labs/papercraft/commits/" + ("b" * 40): {
                "commit": {
                    "verification": {"verified": True, "reason": "valid"},
                },
            },
        }

        with patch.object(module, "gh_api", side_effect=responses.__getitem__):
            result = module.check_release("Alyx-Labs/papercraft", "v0.10.0")

        self.assertTrue(result["commit_verified"])
        self.assertFalse(result["tag_verified"])
        self.assertEqual(result["tag_reason"], "unsigned")

    def test_check_release_treats_lightweight_tag_as_commit_verification(self):
        responses = {
            "repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0": {
                "object": {"type": "commit", "sha": "b" * 40},
            },
            "repos/Alyx-Labs/papercraft/commits/" + ("b" * 40): {
                "commit": {
                    "verification": {"verified": True, "reason": "valid"},
                },
            },
        }

        with patch.object(module, "gh_api", side_effect=responses.__getitem__):
            result = module.check_release("Alyx-Labs/papercraft", "v0.10.0")

        self.assertEqual(result["object_type"], "commit")
        self.assertTrue(result["commit_verified"])
        self.assertFalse(result["tag_verified"])

    def test_main_exit_codes(self):
        verified = {
            "tag": "v0.10.0",
            "object_type": "tag",
            "target_sha": "b" * 40,
            "commit_verified": True,
            "commit_reason": "valid",
            "tag_verified": True,
            "tag_reason": "valid",
        }
        unsigned = dict(verified, tag_verified=False, tag_reason="unsigned")

        with (
            patch.object(module, "check_release", return_value=verified),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            self.assertEqual(
                module.main(
                    ["--tag", "v0.10.0", "--repo", "Alyx-Labs/papercraft", "--require-verified"]
                ),
                0,
            )

        with (
            patch.object(module, "check_release", return_value=unsigned),
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            self.assertEqual(
                module.main(
                    ["--tag", "v0.10.0", "--repo", "Alyx-Labs/papercraft", "--require-verified"]
                ),
                1,
            )

    def test_gh_api_reports_command_and_json_failures(self):
        failed = subprocess.CompletedProcess(
            args=["gh"],
            returncode=1,
            stdout="",
            stderr="HTTP 404",
        )
        with patch.object(module.subprocess, "run", return_value=failed):
            with self.assertRaises(module.SignatureCheckError):
                module.gh_api("repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0")

        invalid = subprocess.CompletedProcess(
            args=["gh"],
            returncode=0,
            stdout="not json",
            stderr="",
        )
        with patch.object(module.subprocess, "run", return_value=invalid):
            with self.assertRaises(module.SignatureCheckError):
                module.gh_api("repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0")

        valid = subprocess.CompletedProcess(
            args=["gh"],
            returncode=0,
            stdout=json.dumps({"ok": True}),
            stderr="",
        )
        with patch.object(module.subprocess, "run", return_value=valid):
            self.assertEqual(module.gh_api("repos/Alyx-Labs/papercraft/git/ref/tags/v0.10.0"), {"ok": True})


if __name__ == "__main__":
    unittest.main()

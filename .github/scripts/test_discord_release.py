import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("discord_release.py")
spec = importlib.util.spec_from_file_location("discord_release", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class DiscordReleaseTests(unittest.TestCase):
    def test_embed_flags_follow_version_rule(self):
        cases = (
            ("0.8.1", True),
            ("0.8.2", True),
            ("v0.8.2", True),
            ("0.9.0", False),
            ("v0.9.0", False),
            ("1.0.0", False),
            ("1.1.0", False),
            ("0.9.0-alpha", False),
            ("v0.9.0-alpha", False),
            ("1.0.0-rc.1", False),
            ("0.8.2-alpha", True),
            ("v0.8.2-rc.1", True),
        )
        for tag, suppressed in cases:
            with self.subTest(tag=tag):
                payload = module.build_discord_payload(tag, "release announcement")
                self.assertEqual(payload["content"], "release announcement")
                self.assertEqual(payload["allowed_mentions"], {"parse": []})
                if suppressed:
                    self.assertEqual(payload.get("flags"), 4)
                else:
                    self.assertNotIn("flags", payload)

    def test_invalid_tags_suppress_embeds_safely(self):
        invalid_tags = ("", "release", "0.9", "0.9.0.1", "v0.9.0_alpha")
        for tag in invalid_tags:
            with self.subTest(tag=tag):
                payload = module.build_discord_payload(tag, "release announcement")
                self.assertEqual(payload.get("flags"), 4)
        self.assertTrue(module.should_suppress_embeds(None))
        self.assertTrue(module.should_suppress_embeds(900))
        self.assertTrue(module.should_suppress_embeds("v" + "9" * 200 + ".0.0"))

    def test_generated_notes_are_categorized_and_cleaned(self):
        body = """## What's Changed
## Features
* feat: Add freehand shape recognition by @alice in https://github.com/Alyx-Labs/papercraft/pull/10
* chore: update internal release tooling by @bob in https://github.com/Alyx-Labs/papercraft/pull/11
## Bug Fixes
* fix: Prevent stylus crashes (#12) by @alice in https://github.com/Alyx-Labs/papercraft/pull/12
## Improvements
* perf: Render large notebooks faster by @bob in https://github.com/Alyx-Labs/papercraft/pull/13
### New Contributors
* @alice made their first contribution in https://github.com/Alyx-Labs/papercraft/pull/10
**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v1...v2
"""
        categories = module.parse_release_notes(body)
        self.assertEqual(categories["Features"], ["Add freehand shape recognition"])
        self.assertEqual(categories["Bug Fixes"], ["Prevent stylus crashes"])
        self.assertEqual(
            categories["Improvements"], ["Render large notebooks faster"]
        )

    def test_exact_announcement_shape_and_plain_urls(self):
        body = """**Features**
• Add notebook folders

**Bug Fixes**
- fix: Preserve custom paper colors
"""
        message = module.build_announcement(
            "v0.9.0",
            "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0",
            body,
        )
        self.assertEqual(
            message,
            """**PaperCraft v0.9.0 Alpha**

**Features**
• Add notebook folders

**Bug Fixes**
• Preserve custom paper colors

**Download:** https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0
**Try on the Web:** https://web.papercraft.ink/""",
        )
        self.assertNotIn("<https://", message)

    def test_truncation_preserves_complete_lines_and_footer(self):
        body = "## Improvements\n" + "\n".join(
            f"* Improvement number {index} {'details 😀 ' * 15}"
            for index in range(150)
        )
        message = module.build_announcement(
            "v0.9.0",
            "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0",
            body,
        )
        self.assertLessEqual(module.discord_length(message), 2000)
        self.assertTrue(message.startswith("**PaperCraft v0.9.0 Alpha**\n\n"))
        self.assertTrue(
            message.endswith(
                "**Download:** https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0\n"
                "**Try on the Web:** https://web.papercraft.ink/"
            )
        )
        complete_bullets = {
            f"• Improvement number {index} {'details 😀 ' * 15}".rstrip()
            for index in range(150)
        }
        included_bullets = [
            line for line in message.splitlines() if line.startswith("• Improvement")
        ]
        self.assertTrue(included_bullets)
        for bullet in included_bullets:
            self.assertIn(bullet, complete_bullets)

    def test_custom_notes_do_not_call_github_or_expose_secret(self):
        release = {
            "id": 7,
            "tag_name": "v0.9.0",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0",
            "body": "## Features\n* Add \"quoted\" text & symbols",
        }
        with tempfile.TemporaryDirectory() as directory:
            event_path = Path(directory) / "event.json"
            event_path.write_text(json.dumps({"release": release}), encoding="utf-8")
            captured = []
            with (
                patch.dict(
                    os.environ,
                    {
                        "DISCORD_BOT_TOKEN": "secret-token",
                        "GH_TOKEN": "github-token",
                        "GITHUB_REPOSITORY": "Alyx-Labs/papercraft",
                        "GITHUB_EVENT_PATH": str(event_path),
                    },
                    clear=True,
                ),
                patch.object(
                    module,
                    "api_request",
                    side_effect=lambda **kwargs: captured.append(kwargs) or {},
                ),
                patch.object(sys, "stdout", new_callable=io.StringIO) as stdout,
            ):
                self.assertEqual(module.main(), 0)
        self.assertEqual(len(captured), 1)
        request = captured[0]
        self.assertEqual(request["service"], "Discord")
        self.assertEqual(request["authorization_scheme"], "Bot")
        self.assertEqual(request["token"], "secret-token")
        self.assertEqual(request["payload"]["allowed_mentions"], {"parse": []})
        self.assertNotIn("flags", request["payload"])
        self.assertIn('Add "quoted" text & symbols', request["payload"]["content"])
        self.assertNotIn("secret-token", stdout.getvalue())
        json.dumps(request["payload"])

    def test_empty_notes_are_generated_before_announcement(self):
        release = {
            "id": 8,
            "tag_name": "v0.9.1",
            "target_commitish": "main",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.1",
            "body": "",
        }
        calls = []

        def fake_github(**kwargs):
            calls.append(kwargs)
            if kwargs["method"] == "POST":
                return {"body": "## Bug Fixes\n* fix: Restore pressure sensitivity"}
            return {}

        with patch.object(module, "github_request", side_effect=fake_github):
            body = module.ensure_release_notes(
                release, "Alyx-Labs/papercraft", "github-token"
            )
        self.assertEqual(body, "## Bug Fixes\n* fix: Restore pressure sensitivity")
        self.assertEqual([call["method"] for call in calls], ["POST", "PATCH"])
        self.assertEqual(calls[1]["payload"], {"body": body})

    def test_workflow_dispatch_fetches_release_by_id(self):
        release = {
            "id": 9,
            "tag_name": "v0.9.2",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.2",
            "body": "## Features\n* Add web export",
        }
        with patch.object(module, "github_request", return_value=release) as request:
            actual = module.event_release(
                {"inputs": {"release_id": "9"}},
                "Alyx-Labs/papercraft",
                "github-token",
            )
        self.assertEqual(actual, release)
        self.assertEqual(request.call_args.kwargs["method"], "GET")
        self.assertEqual(request.call_args.kwargs["path"], "/releases/9")

    def test_discord_request_uses_bot_header_and_safe_json(self):
        class FakeResponse:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self, _limit):
                return b"{}"

        with patch.object(module, "urlopen", return_value=FakeResponse()) as request:
            module.api_request(
                method="POST",
                url=module.DISCORD_API_URL,
                token="secret-token",
                authorization_scheme="Bot",
                service="Discord",
                payload={"content": 'Quotes " and newlines\nare safe 😀'},
            )
        actual = request.call_args.args[0]
        self.assertEqual(actual.get_header("Authorization"), "Bot secret-token")
        self.assertEqual(
            actual.get_header("Content-type"), "application/json; charset=utf-8"
        )
        self.assertEqual(
            json.loads(actual.data.decode("utf-8"))["content"],
            'Quotes " and newlines\nare safe 😀',
        )


if __name__ == "__main__":
    unittest.main()

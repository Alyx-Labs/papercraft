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

    def test_truncation_balances_categories_without_starving_later_sections(self):
        body = "\n".join(
            [
                "## Features",
                *[f"* Feature {i}: {'summary ' * 25}" for i in range(8)],
                "## Improvements",
                *[f"* Improvement {i}: {'summary ' * 25}" for i in range(8)],
                "## Bug Fixes",
                *[f"* Fix {i}: {'summary ' * 25}" for i in range(8)],
            ]
        )
        message = module.build_announcement(
            "v0.9.0",
            "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0",
            body,
        )
        self.assertLessEqual(module.discord_length(message), 2000)
        self.assertIn("**Features**\n• Feature 0:", message)
        self.assertIn("**Improvements**\n• Improvement 0:", message)
        self.assertIn("**Bug Fixes**\n• Fix 0:", message)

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

    def test_other_changes_heading_maps_to_improvements(self):
        body = """## What's Changed
## Other Changes
* Improve stylus tilt smoothing by @alice in https://github.com/Alyx-Labs/papercraft/pull/44
"""
        categories = module.parse_release_notes(body)
        self.assertEqual(
            categories,
            {"Improvements": ["Improve stylus tilt smoothing"]},
        )

    def test_commit_summary_cleaning_strips_hashes_prs_handles_and_prefixes(self):
        cases = (
            (
                "a1b2c3d feat(ui): add dark studio toggle (#42) by @alice in https://github.com/Alyx-Labs/papercraft/pull/42",
                ("Add dark studio toggle", "feat"),
            ),
            (
                "fix: prevent crash on macOS trackpad (#19) [skip ci]",
                ("Prevent crash on macOS trackpad", "fix"),
            ),
            (
                "docs: refresh community and web demo links [skip ci]",
                ("Refresh community and web demo links", "docs"),
            ),
            (
                "Update brush thickness presets (@bob) (9d339bf)",
                ("Update brush thickness presets", None),
            ),
            (
                "fix: macOS bundle signing fallback",
                ("macOS bundle signing fallback", "fix"),
            ),
        )
        for raw, expected in cases:
            with self.subTest(raw=raw):
                self.assertEqual(module.clean_summary(raw), expected)

    def test_ai_structured_notes_are_preserved_without_overwriting(self):
        body = """**Features**
• Add circular-buffer handwriting stabilization popover
• Support custom paper grid templates

**Improvements**
• Streamline notebook thumbnail loading in the left sidebar

**Bug Fixes**
• Prevent accidental pen switches when hovering with a stylus
"""
        release = {
            "id": 84,
            "tag_name": "v0.8.4",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.4",
            "body": body,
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
                    "github_request",
                    side_effect=AssertionError("Should not call GitHub API"),
                ),
                patch.object(
                    module,
                    "api_request",
                    side_effect=lambda **kwargs: captured.append(kwargs) or {},
                ),
                patch.object(sys, "stdout", new_callable=io.StringIO),
            ):
                self.assertEqual(module.main(), 0)

        self.assertEqual(len(captured), 1)
        payload = captured[0]["payload"]
        self.assertEqual(payload.get("flags"), 4)
        self.assertEqual(
            payload["content"],
            """**PaperCraft v0.8.4 Alpha**

**Features**
• Add circular-buffer handwriting stabilization popover
• Support custom paper grid templates

**Improvements**
• Streamline notebook thumbnail loading in the left sidebar

**Bug Fixes**
• Prevent accidental pen switches when hovering with a stylus

**Download:** https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.4
**Try on the Web:** https://web.papercraft.ink/""",
        )

    def test_beta_tag_uses_beta_stage_label_and_respects_embed_rule(self):
        body = "**Features**\n• Add beta feedback form"
        minor_beta = module.build_announcement(
            "v0.9.0-beta.1",
            "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.0-beta.1",
            body,
        )
        self.assertTrue(minor_beta.startswith("**PaperCraft v0.9.0-beta.1 Beta**\n\n"))
        self.assertNotIn("flags", module.build_discord_payload("v0.9.0-beta.1", minor_beta))
        self.assertEqual(
            module.build_discord_payload("v0.8.4-beta.1", minor_beta).get("flags"), 4
        )

    @staticmethod
    def _init_sample_repo(repo_dir: Path) -> None:
        def git(*args: str) -> None:
            subprocess.run(
                ["git", *args],
                cwd=str(repo_dir),
                check=True,
                capture_output=True,
                text=True,
            )

        git("init")
        git("config", "user.email", "test@example.com")
        git("config", "user.name", "Test User")
        (repo_dir / "README.md").write_text("init\n", encoding="utf-8")
        git("add", "README.md")
        git("commit", "-m", "chore(release): bump version to v0.8.2")
        git("tag", "v0.8.2")

        commits = [
            "docs: refresh community and web demo links [skip ci]",
            "feat: add automated GitHub release notes and Discord announcements (#15)",
            "fix(canvas): prevent crash when erasing empty stroke by @alice",
            "perf: cache page thumbnails across switches",
            "refactor: simplify toolbar state management",
            "Update default grid spacing to match A4 margins",
            "ci: cache rust target directory",
            "chore(release): bump version to v0.8.3",
        ]
        for idx, subject in enumerate(commits):
            (repo_dir / "README.md").write_text(f"step {idx}\n", encoding="utf-8")
            git("add", "README.md")
            git("commit", "-m", subject)
        git("tag", "v0.8.3")

    def test_empty_and_boilerplate_bodies_fall_back_to_git_commits(self):
        with tempfile.TemporaryDirectory() as directory:
            repo_dir = Path(directory)
            self._init_sample_repo(repo_dir)
            boilerplate_bodies = (
                "",
                "<!-- Release notes generated using configuration in .github/release.yml at v0.8.3 -->\n\n"
                "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3",
                "## What's Changed\n\n### New Contributors\n* @alice made their first contribution in https://github.com/Alyx-Labs/papercraft/pull/1\n\n"
                "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3",
                "## What's Changed\n* chore: update internal scripts\n",
            )
            for body in boilerplate_bodies:
                with self.subTest(body=body):
                    message = module.build_announcement(
                        "v0.8.3",
                        "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3",
                        body,
                        repo_dir=repo_dir,
                    )
                    self.assertNotIn(
                        "See the full release notes for details about this alpha release.",
                        message,
                    )
                    self.assertEqual(
                        message,
                        """**PaperCraft v0.8.3 Alpha**

**Features**
• Add automated GitHub release notes and Discord announcements

**Improvements**
• Refresh community and web demo links
• Cache page thumbnails across switches
• Simplify toolbar state management
• Update default grid spacing to match A4 margins

**Bug Fixes**
• Prevent crash when erasing empty stroke

**Download:** https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3
**Try on the Web:** https://web.papercraft.ink/""",
                    )

    def test_ensure_release_notes_repairs_boilerplate_body_via_git_fallback(self):
        with tempfile.TemporaryDirectory() as directory:
            repo_dir = Path(directory)
            self._init_sample_repo(repo_dir)
            release = {
                "id": 83,
                "tag_name": "v0.8.3",
                "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3",
                "body": (
                    "<!-- Release notes generated using configuration in .github/release.yml at v0.8.3 -->\n\n"
                    "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3"
                ),
            }
            calls = []

            def fake_github(**kwargs):
                calls.append(kwargs)
                return {}

            with patch.object(module, "github_request", side_effect=fake_github):
                notes = module.ensure_release_notes(
                    release,
                    "Alyx-Labs/papercraft",
                    "github-token",
                    repo_dir=repo_dir,
                )

            self.assertEqual([c["method"] for c in calls], ["PATCH"])
            self.assertEqual(calls[0]["path"], "/releases/83")
            self.assertIn("### Features", notes)
            self.assertIn(
                "* Add automated GitHub release notes and Discord announcements",
                notes,
            )
            self.assertIn("### Bug Fixes", notes)
            self.assertIn(
                "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3",
                notes,
            )

    def test_ensure_notes_only_cli_mode_updates_github_without_discord(self):
        with tempfile.TemporaryDirectory() as directory:
            repo_dir = Path(directory)
            self._init_sample_repo(repo_dir)
            release = {
                "id": 83,
                "tag_name": "v0.8.3",
                "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3",
                "body": "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3",
            }
            calls = []

            def fake_github(**kwargs):
                calls.append(kwargs)
                if kwargs["method"] == "GET":
                    return release
                return {}

            env = {
                "GH_TOKEN": "github-token",
                "GITHUB_REPOSITORY": "Alyx-Labs/papercraft",
                "PATH": os.environ.get("PATH", ""),
            }
            for win_var in ("SYSTEMROOT", "SystemRoot", "COMSPEC", "ComSpec"):
                if win_var in os.environ:
                    env[win_var] = os.environ[win_var]

            with (
                patch.dict(os.environ, env, clear=True),
                patch.object(module, "DEFAULT_REPO_DIR", repo_dir),
                patch.object(module, "github_request", side_effect=fake_github),
                patch.object(
                    module,
                    "api_request",
                    side_effect=AssertionError("Should not call Discord API"),
                ),
                patch.object(sys, "stdout", new_callable=io.StringIO),
            ):
                exit_code = module.main(["--ensure-notes-only", "--release-id", "83"])

            self.assertEqual(exit_code, 0)
            self.assertEqual([c["method"] for c in calls], ["GET", "PATCH"])
            self.assertIn(
                "Add automated GitHub release notes and Discord announcements",
                calls[1]["payload"]["body"],
            )

    def test_real_repo_v083_fallback_produces_non_placeholder_notes(self):
        if module.find_previous_tag("v0.8.3") is None:
            self.skipTest("v0.8.3 tag history is unavailable in shallow clone")
        message = module.build_announcement(
            "v0.8.3",
            "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3",
            "<!-- Release notes generated -->\n\n**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3",
        )
        self.assertNotIn(
            "See the full release notes for details about this alpha release.",
            message,
        )
        self.assertIn("**Features**", message)
        self.assertIn(
            "Add automated GitHub release notes and Discord release announcements",
            message,
        )
        self.assertIn("**Improvements**", message)
        self.assertIn("Refresh community and web demo links", message)

    def test_main_skips_discord_for_draft_and_prerelease_while_allowing_ensure_notes_only(self):
        base_env = {
            "GH_TOKEN": "github-token",
            "DISCORD_BOT_TOKEN": "discord-token",
            "GITHUB_REPOSITORY": "Alyx-Labs/papercraft",
            "PATH": os.environ.get("PATH", ""),
        }
        for win_var in ("SYSTEMROOT", "SystemRoot", "COMSPEC", "ComSpec"):
            if win_var in os.environ:
                base_env[win_var] = os.environ[win_var]

        for flag in ("draft", "prerelease"):
            with self.subTest(flag=flag):
                release = {
                    "id": 99,
                    "tag_name": "v0.9.7-rc.1" if flag == "prerelease" else "v0.9.7",
                    "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.9.7-rc.1",
                    "body": "## Features\n- Added safety check\n",
                    "draft": flag == "draft",
                    "prerelease": flag == "prerelease",
                }
                with (
                    patch.dict(os.environ, base_env, clear=True),
                    patch.object(module, "github_request", return_value=release),
                    patch.object(
                        module,
                        "api_request",
                        side_effect=AssertionError("Should not post draft/prerelease to Discord"),
                    ),
                    patch.object(sys, "stdout", new_callable=io.StringIO) as stdout_buf,
                ):
                    rc = module.main(["--release-id", "99"])
                self.assertEqual(rc, 0)
                self.assertIn("Skipping Discord announcement", stdout_buf.getvalue())

        # --ensure-notes-only must still run cleanly on a prerelease without posting to Discord.
        with tempfile.TemporaryDirectory() as directory:
            repo_dir = Path(directory)
            self._init_sample_repo(repo_dir)
            subprocess.run(
                ["git", "-C", str(repo_dir), "tag", "v0.8.3-rc.1", "v0.8.3"],
                check=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            pre_release = {
                "id": 100,
                "tag_name": "v0.8.3-rc.1",
                "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.8.3-rc.1",
                "body": "**Full Changelog**: https://github.com/Alyx-Labs/papercraft/compare/v0.8.2...v0.8.3-rc.1",
                "draft": False,
                "prerelease": True,
            }
            calls = []

            def fake_github(**kwargs):
                calls.append(kwargs)
                return pre_release if kwargs["method"] == "GET" else {}

            with (
                patch.dict(os.environ, base_env, clear=True),
                patch.object(module, "DEFAULT_REPO_DIR", repo_dir),
                patch.object(module, "github_request", side_effect=fake_github),
                patch.object(
                    module,
                    "api_request",
                    side_effect=AssertionError("Should not call Discord API"),
                ),
                patch.object(sys, "stdout", new_callable=io.StringIO),
            ):
                rc = module.main(["--ensure-notes-only", "--release-id", "100"])
            self.assertEqual(rc, 0)
            self.assertEqual([c["method"] for c in calls], ["GET", "PATCH"])

    def test_clean_tags_derive_alpha_beta_and_stable_stages(self):
        cases = (
            ("v0.9.6", "Alpha", "**PaperCraft v0.9.6 Alpha**", "this alpha release."),
            ("v0.10.0", "Alpha", "**PaperCraft v0.10.0 Alpha**", "this alpha release."),
            ("v0.11.0", "Beta", "**PaperCraft v0.11.0 Beta**", "this beta release."),
            ("v0.99.4-rc.1", "Beta", "**PaperCraft v0.99.4-rc.1 Beta**", "this beta release."),
            ("v1.0.0", "", "**PaperCraft v1.0.0**", "about this release."),
            ("v1.0.0-rc.1", "Beta", "**PaperCraft v1.0.0-rc.1 Beta**", "this beta release."),
            ("v0.10.0-alpha.1", "Alpha", "**PaperCraft v0.10.0-alpha.1 Alpha**", "this alpha release."),
        )
        for tag, expected_stage, expected_header, expected_fallback_tail in cases:
            with self.subTest(tag=tag):
                self.assertEqual(module.release_stage_label(tag), expected_stage)
                msg = module.build_announcement(
                    tag,
                    f"https://github.com/Alyx-Labs/papercraft/releases/tag/{tag}",
                    "**Features**\n• Add tablet improvements",
                )
                self.assertTrue(msg.startswith(expected_header + "\n\n"))
                fallback = module.render_announcement(
                    tag,
                    f"https://github.com/Alyx-Labs/papercraft/releases/tag/{tag}",
                    {"Improvements": [module._fallback_release_summary(tag)]},
                )
                self.assertIn(expected_fallback_tail, fallback)
        # v1.0.0 stable minor/major release (patch == 0) permits Discord link embeds.
        self.assertNotIn(
            "flags", module.build_discord_payload("v1.0.0", "**PaperCraft v1.0.0**")
        )

    def test_obtainium_guide_section_is_excluded_from_notes_and_posted_as_followup(self):
        obtainium_guide = (
            "# How to install and update PaperCraft on Android via Obtainium\n\n"
            "The easiest way to keep **PaperCraft** up to date on Android is using **Obtainium**.\n\n"
            "## Step-by-step in Obtainium\n"
            "1. Download and install [Obtainium](<https://obtainium.imranr.dev/>).\n"
            "2. Open [Add PaperCraft to Obtainium](<https://apps.obtainium.imranr.dev/redirect.html?r=obtainium%3A%2F%2Fadd%2Fhttps%3A%2F%2Fgithub.com%2FAlyx-Labs%2Fpapercraft>).\n\n"
            "https://raw.githubusercontent.com/ImranR98/Obtainium/main/assets/graphics/badge_obtainium.png"
        )
        body = (
            "**Features**\n"
            "- Add Infinite Theme Presets Studio\n\n"
            "**Bug Fixes**\n"
            "- Fix blurred icons at fractional display scale\n\n"
            "---\n\n"
            + obtainium_guide
        )
        self.assertEqual(
            module.parse_release_notes(body),
            {
                "Features": ["Add Infinite Theme Presets Studio"],
                "Bug Fixes": ["Fix blurred icons at fractional display scale"],
            },
        )
        release = {
            "id": 110,
            "tag_name": "v0.11.0",
            "html_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.11.0",
            "body": body,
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
                    "github_request",
                    side_effect=AssertionError("Should not call GitHub API"),
                ),
                patch.object(
                    module,
                    "api_request",
                    side_effect=lambda **kwargs: captured.append(kwargs) or {},
                ),
                patch.object(sys, "stdout", new_callable=io.StringIO),
            ):
                self.assertEqual(module.main(), 0)

        self.assertEqual(len(captured), 2)
        first_payload = captured[0]["payload"]
        second_payload = captured[1]["payload"]
        self.assertIn("**PaperCraft v0.11.0 Beta**", first_payload["content"])
        self.assertNotIn("Obtainium", first_payload["content"])
        self.assertEqual(second_payload["content"], obtainium_guide)
        self.assertEqual(second_payload["allowed_mentions"], {"parse": []})
        self.assertNotIn("flags", second_payload)


if __name__ == "__main__":
    unittest.main()

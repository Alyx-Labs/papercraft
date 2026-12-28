import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("prepare_release.py")
spec = importlib.util.spec_from_file_location("prepare_release", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class PrepareReleaseTests(unittest.TestCase):
    def test_parse_clean_version_handles_stable_and_prerelease(self):
        self.assertEqual(module.parse_clean_version("0.10.0"), ("0.10.0", "0.10.0", False))
        self.assertEqual(module.parse_clean_version("v0.10.0-rc.3"), ("0.10.0-rc.3", "0.10.0", True))
        self.assertEqual(module.parse_clean_version("1.0.0"), ("1.0.0", "1.0.0", False))
        for bad in ("", "0.10", "1.2.3.4", "1.0.0\nbad"):
            with self.assertRaises(ValueError):
                module.parse_clean_version(bad)

    def test_update_cargo_toml_only_touches_workspace_package_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            cargo = Path(tmp) / "Cargo.toml"
            cargo.write_text(
                '[workspace]\nmembers = ["crates/*"]\n\n'
                '[workspace.package]\nversion = "0.9.6"\nedition = "2024"\n\n'
                '[workspace.dependencies]\nwinres = "0.1.12"\nversion = "9.9.9"\n',
                encoding="utf-8",
            )
            changed = module.update_cargo_toml(cargo, "0.10.0")
            self.assertTrue(changed)
            text = cargo.read_text(encoding="utf-8")
            self.assertIn('[workspace.package]\nversion = "0.10.0"\nedition = "2024"', text)
            self.assertIn('winres = "0.1.12"', text)
            self.assertIn('version = "9.9.9"', text)

    def test_update_readme_version_transitions_alpha_to_beta_to_stable(self):
        with tempfile.TemporaryDirectory() as tmp:
            readme = Path(tmp) / "README.md"
            readme.write_text(
                '<a href="https://github.com/Alyx-Labs/papercraft/releases/latest">'
                '<img alt="Release v0.9.6-alpha" '
                'src="https://img.shields.io/badge/release-v0.9.6--alpha-f59e0b?style=flat-square"></a>\n'
                'Pre-built binaries are published on [GitHub Releases (`v0.9.6-alpha`)]'
                '(https://github.com/Alyx-Labs/papercraft/releases/latest) for **Windows**.\n',
                encoding="utf-8",
            )
            module.update_readme_version(readme, "0.10.0")
            alpha_text = readme.read_text(encoding="utf-8")
            self.assertIn('alt="Release v0.10.0-alpha"', alpha_text)
            self.assertIn("badge/release-v0.10.0--alpha-f59e0b", alpha_text)
            self.assertIn("[GitHub Releases (`v0.10.0-alpha`)]", alpha_text)

            module.update_readme_version(readme, "0.11.0")
            beta_text = readme.read_text(encoding="utf-8")
            self.assertIn('alt="Release v0.11.0-beta"', beta_text)
            self.assertIn("badge/release-v0.11.0--beta-f59e0b", beta_text)
            self.assertIn("[GitHub Releases (`v0.11.0-beta`)]", beta_text)

            module.update_readme_version(readme, "1.0.0")
            stable_text = readme.read_text(encoding="utf-8")
            self.assertIn('alt="Release v1.0.0"', stable_text)
            self.assertIn("badge/release-v1.0.0-f59e0b", stable_text)
            self.assertIn("[GitHub Releases (`v1.0.0`)]", stable_text)

            green_readme = Path(tmp) / "README_green.md"
            green_readme.write_text(
                '<img alt="Release v0.10.0-alpha" '
                'src="https://img.shields.io/badge/release-v0.10.0--alpha-10b981?style=flat-square">\n'
                '[GitHub Releases (`v0.10.0-alpha`)](https://github.com/Alyx-Labs/papercraft/releases/latest)\n',
                encoding="utf-8",
            )
            module.update_readme_version(green_readme, "0.11.0")
            green_beta = green_readme.read_text(encoding="utf-8")
            self.assertIn('alt="Release v0.11.0-beta"', green_beta)
            self.assertIn("badge/release-v0.11.0--beta-10b981", green_beta)
            self.assertIn("[GitHub Releases (`v0.11.0-beta`)]", green_beta)

    def test_prepare_release_updates_files_and_changelog_end_to_end(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args: str) -> None:
                subprocess.run(
                    ["git", "-C", str(root), *args],
                    check=True,
                    capture_output=True,
                    text=True,
                )

            git("init")
            git("config", "user.name", "Test")
            git("config", "user.email", "test@example.com")

            (root / "Cargo.toml").write_text(
                '[workspace.package]\nversion = "0.9.6"\n', encoding="utf-8"
            )
            (root / ".github" / "workflows").mkdir(parents=True)
            (root / ".github" / "workflows" / "release.yml").write_text(
                '          else\n            APP_VER="0.9.6"\n          fi\n',
                encoding="utf-8",
            )
            (root / "README.md").write_text(
                '<img alt="Release v0.9.6-alpha" '
                'src="https://img.shields.io/badge/release-v0.9.6--alpha-f59e0b?style=flat-square">\n'
                '[GitHub Releases (`v0.9.6-alpha`)](https://github.com/Alyx-Labs/papercraft/releases/latest)\n',
                encoding="utf-8",
            )
            ver_props = root / "apps" / "papercraft-android" / "android" / "version.properties"
            ver_props.parent.mkdir(parents=True)
            ver_props.write_text("VERSION_NAME=0.9.6\nVERSION_CODE=90699\n", encoding="utf-8")
            default_chg = (
                root / "fastlane" / "metadata" / "android" / "en-US" / "changelogs" / "default.txt"
            )
            default_chg.parent.mkdir(parents=True)
            default_chg.write_text("General improvements.\n", encoding="utf-8")

            git("add", ".")
            git("commit", "-m", "chore(release): bump version to 0.9.6")
            git("tag", "v0.9.6")

            (root / "feature.txt").write_text("new feature\n", encoding="utf-8")
            git("add", "feature.txt")
            git("commit", "-m", "feat: add verified release signing")

            # Prerelease skips README.md update.
            pre_meta = module.prepare_release(
                repo_root=root,
                raw_version="0.10.0-rc.3",
                skip_cargo_lock=True,
                write_changelog=False,
            )
            self.assertEqual(pre_meta["tag"], "v0.10.0-rc.3")
            self.assertTrue(pre_meta["is_prerelease"])
            self.assertIn("v0.9.6-alpha", (root / "README.md").read_text(encoding="utf-8"))
            self.assertIn('APP_VER="0.10.0"', (root / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8"))
            self.assertIn("VERSION_NAME=0.10.0-rc.3", ver_props.read_text(encoding="utf-8"))

            # Stable release updates README.md and generates fastlane changelog from unreleased commits.
            stable_meta = module.prepare_release(
                repo_root=root,
                raw_version="0.10.0",
                skip_cargo_lock=True,
                write_changelog=True,
            )
            self.assertEqual(stable_meta["version_code"], 100099)
            self.assertFalse(stable_meta["is_prerelease"])
            self.assertIn("v0.10.0-alpha", (root / "README.md").read_text(encoding="utf-8"))
            chg = default_chg.parent / "100099.txt"
            self.assertTrue(chg.is_file())
            self.assertIn("Add verified release signing", chg.read_text(encoding="utf-8"))

    def test_release_workflow_appends_beta_suffix_to_public_release_titles(self):
        workflow = (
            Path(__file__).resolve().parents[2] / ".github" / "workflows" / "release.yml"
        ).read_text(encoding="utf-8")

        self.assertIn("RELEASE_TITLE_SUFFIX: Beta", workflow)
        self.assertIn("release_title: ${{ steps.meta.outputs.release_title }}", workflow)
        self.assertIn('if [ "${is_pre}" = "false" ] && [ -n "${title_suffix}" ]; then', workflow)
        self.assertIn('release_title="PaperCraft ${tag} ${title_suffix}"', workflow)
        self.assertIn('release_title="PaperCraft ${tag}"', workflow)
        self.assertIn('echo "release_title=${release_title}" >> "$GITHUB_OUTPUT"', workflow)
        self.assertIn("RELEASE_TAG: ${{ needs.resolve.outputs.tag }}", workflow)
        self.assertIn("RELEASE_TITLE: ${{ needs.resolve.outputs.release_title }}", workflow)
        self.assertIn("publish_github_release.py", workflow)
        self.assertNotIn("softprops/action-gh-release", workflow)

    def test_wasm_release_build_preserves_target_features(self):
        repo_root = Path(__file__).resolve().parents[2]
        cargo_toml = (repo_root / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('[profile.release.package.papercraft-web]\nstrip = "none"', cargo_toml)

        for workflow_name in ("release.yml", "ci.yml", "pages.yml"):
            workflow = (repo_root / ".github" / "workflows" / workflow_name).read_text(
                encoding="utf-8"
            )
            self.assertIn("CARGO_PROFILE_RELEASE_STRIP: none", workflow)

    def test_workflows_configure_macos_arm64_and_x86_64_cross_compilation(self):
        repo_root = Path(__file__).resolve().parents[2]
        release_path = repo_root / ".github" / "workflows" / "release.yml"
        ci_path = repo_root / ".github" / "workflows" / "ci.yml"
        release_yml = release_path.read_text(encoding="utf-8")
        ci_yml = ci_path.read_text(encoding="utf-8")

        for expected in (
            "os: xcode-27",
            "target: aarch64-apple-darwin",
            "macos_arch: arm64",
            "artifact: papercraft-macos-arm64.dmg",
            "server_artifact: papercraft-server-macos-arm64.dmg",
            "tar_artifact: papercraft-macos-arm64.tar.gz",
            "server_tar_artifact: papercraft-server-macos-arm64.tar.gz",
            "target: x86_64-apple-darwin",
            "macos_arch: x86_64",
            "artifact: papercraft-macos-x86_64.dmg",
            "server_artifact: papercraft-server-macos-x86_64.dmg",
            "tar_artifact: papercraft-macos-x86_64.tar.gz",
            "server_tar_artifact: papercraft-server-macos-x86_64.tar.gz",
            "key: ${{ matrix.target }}",
            'echo "MACOSX_DEPLOYMENT_TARGET=12.0" >> "$GITHUB_ENV"',
            'echo "SDKROOT=${sdk_path}" >> "$GITHUB_ENV"',
            'actual_arch="$(lipo -archs "${bin}")"',
            '"macos-aarch64": ("papercraft-macos-arm64.tar.gz", "macos-app-tar-gz")',
            '"macos-x86_64": ("papercraft-macos-x86_64.tar.gz", "macos-app-tar-gz")',
            '"macos-aarch64": ("papercraft-server-macos-arm64.tar.gz", "macos-app-tar-gz")',
            '"macos-x86_64": ("papercraft-server-macos-x86_64.tar.gz", "macos-app-tar-gz")',
            'local tar_bundle_name="${8:-${app_name}}"',
            '"Paper Craft Sync" \\',
            '"PaperCraft Server"',
        ):
            self.assertIn(expected, release_yml)

        with tempfile.TemporaryDirectory() as tmp:
            copied = Path(tmp) / "release.yml"
            copied.write_text(release_yml, encoding="utf-8")
            changed = module.update_release_workflow_fallback(copied, "9.9.9")
            self.assertTrue(changed)
            self.assertIn('APP_VER="9.9.9"', copied.read_text(encoding="utf-8"))

        for expected in (
            "macos-check:",
            "runs-on: xcode-27",
            'MACOSX_DEPLOYMENT_TARGET: "12.0"',
            "targets: aarch64-apple-darwin,x86_64-apple-darwin",
            'echo "SDKROOT=$(xcrun --sdk macosx --show-sdk-path)" >> "$GITHUB_ENV"',
            "cargo check --target aarch64-apple-darwin -p papercraft -p papercraft-server",
            "cargo check --target x86_64-apple-darwin -p papercraft -p papercraft-server",
            "cargo clippy --target aarch64-apple-darwin -p papercraft-tablet -p papercraft-updater -p papercraft -p papercraft-server --all-targets --no-deps -- -D warnings",
            "cargo clippy --target x86_64-apple-darwin -p papercraft-tablet -p papercraft-updater -p papercraft -p papercraft-server --all-targets --no-deps -- -D warnings",
        ):
            self.assertIn(expected, ci_yml)

    def test_workflows_package_windows_msi_alongside_portable_exe(self):
        repo_root = Path(__file__).resolve().parents[2]
        release_yml = (repo_root / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        ci_yml = (repo_root / ".github" / "workflows" / "ci.yml").read_text(
            encoding="utf-8"
        )

        for expected in (
            "artifact: papercraft-windows-x86_64-portable.exe",
            "server_artifact: papercraft-server-windows-x86_64-portable.exe",
            "msi_artifact: papercraft-windows-x86_64.msi",
            "server_msi_artifact: papercraft-server-windows-x86_64.msi",
            "dotnet tool update --global wix --version 5.0.2",
            "Add-Content -Path $env:GITHUB_PATH -Value $dotnetTools",
            "wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2",
            'cargo xtask windows-msi --skip-build --version "${{ needs.resolve.outputs.tag }}" --bin-dir "target/${{ matrix.target }}/release" --out-dir "."',
            '"windows-x86_64": ("papercraft-windows-x86_64-portable.exe", "exe")',
            '"windows-x86_64": ("papercraft-windows-x86_64.msi", "msi")',
            '"windows-x86_64": ("papercraft-server-windows-x86_64.msi", "msi")',
            '"installer_assets": manifest_installer_assets',
        ):
            self.assertIn(expected, release_yml)

        for expected in (
            "dotnet tool update --global wix --version 5.0.2",
            "Add-Content -Path $env:GITHUB_PATH -Value $dotnetTools",
            "wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2",
            "cargo xtask windows-msi --skip-build --bin-dir target/debug --out-dir target/msi-ci",
        ):
            self.assertIn(expected, ci_yml)

    def test_web_deploy_is_gated_behind_public_release_publish(self):
        repo_root = Path(__file__).resolve().parents[2]
        pages_yml = (repo_root / ".github" / "workflows" / "pages.yml").read_text(
            encoding="utf-8"
        )
        release_yml = (repo_root / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        cut_release_yml = (
            repo_root / ".github" / "workflows" / "cut-release.yml"
        ).read_text(encoding="utf-8")

        self.assertIn("workflow_dispatch:", pages_yml)
        self.assertNotIn("\n  push:", pages_yml)
        self.assertNotIn("gh workflow run pages.yml", cut_release_yml)

        self.assertIn("trunk build --release --public-url ./", release_yml)
        self.assertIn(
            "cp LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md THIRD-PARTY-LICENSES.md apps/papercraft/assets/branding/LICENSE-brand.txt web-pkg/licenses/",
            release_yml,
        )
        publish_idx = release_yml.index("\n  publish:")
        deploy_idx = release_yml.index("\n  deploy_web:")
        self.assertGreater(deploy_idx, publish_idx)
        self.assertNotIn("upload-pages-artifact", release_yml[:publish_idx])

        deploy_block = release_yml[deploy_idx:]
        for expected in (
            "needs: [resolve, publish]",
            "if: needs.resolve.outputs.is_prerelease != 'true'",
            "actions/upload-pages-artifact@v3",
            "actions/deploy-pages@v4",
            "name: papercraft-web",
            "unzip -q web-artifact/papercraft-web.zip -d pages-dist",
        ):
            self.assertIn(expected, deploy_block)

    def test_ci_and_android_workflows_do_not_run_on_branch_push(self):
        repo_root = Path(__file__).resolve().parents[2]
        for workflow_name in ("ci.yml", "android.yml"):
            workflow = (repo_root / ".github" / "workflows" / workflow_name).read_text(
                encoding="utf-8"
            )
            self.assertNotIn("\n  push:", workflow)
            self.assertIn("\n  pull_request:", workflow)
            self.assertIn("\n  workflow_dispatch:", workflow)

    def test_prepare_release_check_mode_validates_sync_and_catches_drift(self):
        repo_root = Path(__file__).resolve().parents[2]
        tag, errors = module.check_release_sync(repo_root=repo_root)
        self.assertTrue(tag.startswith("v"))
        self.assertEqual(errors, [])

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(
                '[workspace.package]\nversion = "0.17.2"\n', encoding="utf-8"
            )
            release_yml = root / ".github" / "workflows" / "release.yml"
            release_yml.parent.mkdir(parents=True)
            release_yml.write_text(
                '          else\n            APP_VER="0.17.2"\n          fi\n',
                encoding="utf-8",
            )
            readme = root / "README.md"
            readme.write_text(
                '<img alt="Release v0.17.2-beta" '
                'src="https://img.shields.io/badge/release-v0.17.2--beta-10b981?style=flat-square">\n'
                '[GitHub Releases (`v0.17.2-beta`)](https://github.com/Alyx-Labs/papercraft/releases/latest)\n',
                encoding="utf-8",
            )
            ver_props = (
                root / "apps" / "papercraft-android" / "android" / "version.properties"
            )
            ver_props.parent.mkdir(parents=True)
            ver_props.write_text(
                "VERSION_NAME=0.17.2\nVERSION_CODE=170299\n", encoding="utf-8"
            )

            module.prepare_release(
                repo_root=root,
                raw_version="0.18.0",
                skip_cargo_lock=True,
                write_changelog=False,
            )
            tag_out, errs = module.check_release_sync(
                repo_root=root, expected_tag="v0.18.0"
            )
            self.assertEqual(tag_out, "v0.18.0")
            self.assertEqual(errs, [])

            _, tag_errs = module.check_release_sync(
                repo_root=root, expected_tag="v0.18.1"
            )
            self.assertTrue(any("Expected tag" in err for err in tag_errs))

            ver_props.write_text(
                "VERSION_NAME=0.17.9\nVERSION_CODE=170999\n", encoding="utf-8"
            )
            _, props_errs = module.check_release_sync(repo_root=root)
            self.assertTrue(any("VERSION_NAME" in err for err in props_errs))
            self.assertTrue(any("VERSION_CODE" in err for err in props_errs))
            ver_props.write_text(
                "VERSION_NAME=0.18.0\nVERSION_CODE=180099\n", encoding="utf-8"
            )

            release_yml.write_text(
                '          else\n            APP_VER="0.17.2"\n          fi\n',
                encoding="utf-8",
            )
            _, app_ver_errs = module.check_release_sync(repo_root=root)
            self.assertTrue(any("APP_VER" in err for err in app_ver_errs))
            release_yml.write_text(
                '          else\n            APP_VER="0.18.0"\n          fi\n',
                encoding="utf-8",
            )

            readme.write_text(
                '<img alt="Release v0.17.2-beta" '
                'src="https://img.shields.io/badge/release-v0.17.2--beta-10b981?style=flat-square">\n'
                '[GitHub Releases (`v0.17.2-beta`)](https://github.com/Alyx-Labs/papercraft/releases/latest)\n',
                encoding="utf-8",
            )
            _, readme_errs = module.check_release_sync(repo_root=root)
            self.assertTrue(any("README.md" in err for err in readme_errs))

            # Prerelease skips README.md check.
            module.prepare_release(
                repo_root=root,
                raw_version="0.18.0-rc.1",
                skip_cargo_lock=True,
                write_changelog=False,
            )
            pre_tag, pre_errs = module.check_release_sync(
                repo_root=root, expected_tag="v0.18.0-rc.1"
            )
            self.assertEqual(pre_tag, "v0.18.0-rc.1")
            self.assertEqual(pre_errs, [])

    def test_release_workflow_runs_verify_gate_and_locked_builds(self):
        repo_root = Path(__file__).resolve().parents[2]
        release_yml = (repo_root / ".github" / "workflows" / "release.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn("\nconcurrency:\n", release_yml)
        self.assertIn("cancel-in-progress: false", release_yml)
        self.assertIn("cargo build --release --locked --target", release_yml)
        self.assertIn("needs: [resolve, verify, desktop, web, android]", release_yml)

        verify_idx = release_yml.index("\n  verify:")
        desktop_idx = release_yml.index("\n  desktop:")
        verify_block = release_yml[verify_idx:desktop_idx]
        for expected in (
            'prepare_release.py --check --expected-tag "${RELEASE_TAG}"',
            "cargo fmt --all -- --check",
            "cargo xtask layers",
            "cargo clippy --locked --workspace --all-targets -- -D warnings",
            "cargo test --locked --workspace",
            "generate_third_party_licenses.py --check",
            "cargo deny check",
            'python3 -B -m unittest discover -s .github/scripts -p "test_*.py" -v',
        ):
            self.assertIn(expected, verify_block)

    def test_all_workflows_declare_permissions_timeouts_and_safe_concurrency(self):
        import re

        repo_root = Path(__file__).resolve().parents[2]
        workflows_dir = repo_root / ".github" / "workflows"
        workflow_files = sorted(workflows_dir.glob("*.yml"))
        self.assertEqual(len(workflow_files), 8)

        for wf_path in workflow_files:
            text = wf_path.read_text(encoding="utf-8")
            self.assertIn("\npermissions:", text, msg=f"missing permissions in {wf_path.name}")
            jobs_match = re.search(r"(?m)^jobs:\s*$", text)
            self.assertIsNotNone(jobs_match, msg=f"missing jobs section in {wf_path.name}")
            jobs_text = text[jobs_match.end() :]
            job_starts = list(re.finditer(r"(?m)^  ([a-zA-Z0-9_-]+):\s*$", jobs_text))
            self.assertGreater(len(job_starts), 0, msg=f"no jobs found in {wf_path.name}")
            for i, match in enumerate(job_starts):
                end = job_starts[i + 1].start() if i + 1 < len(job_starts) else len(jobs_text)
                job_block = jobs_text[match.start() : end]
                self.assertIn(
                    "\n    timeout-minutes:",
                    job_block,
                    msg=f"job `{match.group(1)}` missing timeout-minutes in {wf_path.name}",
                )

            if wf_path.name in ("ci.yml", "android.yml"):
                self.assertIn("\nconcurrency:", text, msg=f"missing concurrency in {wf_path.name}")
                self.assertIn(
                    "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
                    text,
                    msg=f"bad concurrency cancellation in {wf_path.name}",
                )
                self.assertNotIn("\n  push:", text, msg=f"unexpected push trigger in {wf_path.name}")

            if wf_path.name == "main-check.yml":
                self.assertIn("\n  push:\n    branches: [main]", text)
                self.assertIn("cancel-in-progress: true", text)
                self.assertIn("prepare_release.py --check", text)


if __name__ == "__main__":
    unittest.main()

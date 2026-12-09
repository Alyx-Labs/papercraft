import importlib.util
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import zipfile

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("android_release.py")
spec = importlib.util.spec_from_file_location("android_release", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def _make_png(path: Path, width: int, height: int, *, color_type: int = 6) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    chunk = struct.pack(">I", len(ihdr)) + b"IHDR" + ihdr + b"\x00\x00\x00\x00"
    path.write_bytes(module.PNG_SIGNATURE + chunk)


def _make_synthetic_apk(
    path: Path,
    *,
    abis: tuple[str, ...] = ("arm64-v8a",),
    include_vcs_info: bool = False,
    signing_block_ids: tuple[int, ...] = (),
) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_STORED) as zf:
        zf.writestr("AndroidManifest.xml", b"manifest")
        for abi in abis:
            zf.writestr(f"lib/{abi}/libpapercraft_android.so", b"\x7fELF")
        if include_vcs_info:
            zf.writestr("META-INF/version-control-info.textproto", b"sha: deadbeef")

    if not signing_block_ids:
        return

    raw = path.read_bytes()
    eocd_pos = raw.rfind(b"PK\x05\x06")
    cd_offset = struct.unpack_from("<I", raw, eocd_pos + 16)[0]

    pairs = bytearray()
    for bid in signing_block_ids:
        payload = struct.pack("<I", bid) + b"\x00\x00\x00\x00"
        pairs.extend(struct.pack("<Q", len(payload)))
        pairs.extend(payload)

    block_size = len(pairs) + 8 + 16
    sig_block = (
        struct.pack("<Q", block_size)
        + bytes(pairs)
        + struct.pack("<Q", block_size)
        + module.APK_SIG_BLOCK_MAGIC
    )
    new_cd_offset = cd_offset + len(sig_block)
    updated_tail = bytearray(raw[cd_offset:])
    tail_eocd_pos = updated_tail.rfind(b"PK\x05\x06")
    struct.pack_into("<I", updated_tail, tail_eocd_pos + 16, new_cd_offset)
    path.write_bytes(raw[:cd_offset] + sig_block + bytes(updated_tail))


class AndroidReleaseTests(unittest.TestCase):
    def test_version_code_from_semver_monotonicity_and_bounds(self):
        self.assertEqual(module.version_code_from_semver("0.9.6-alpha"), 90601)
        self.assertEqual(module.version_code_from_semver("0.9.6-alpha.1"), 90602)
        self.assertEqual(module.version_code_from_semver("0.9.6-alpha.99"), 90639)
        self.assertEqual(module.version_code_from_semver("0.9.6-beta.1"), 90641)
        self.assertEqual(module.version_code_from_semver("0.9.6-beta.99"), 90679)
        self.assertEqual(module.version_code_from_semver("v0.9.6-rc.1"), 90681)
        self.assertEqual(module.version_code_from_semver("V0.9.6-rc.99"), 90698)
        self.assertEqual(module.version_code_from_semver("0.9.6"), 90699)
        self.assertEqual(module.version_code_from_semver("0.9.6-dev"), 90600)
        self.assertEqual(module.version_code_from_semver("1.0.0"), 1000099)

        ordered = [
            "0.9.6-dev",
            "0.9.6-alpha",
            "0.9.6-alpha.1",
            "0.9.6-beta.1",
            "0.9.6-rc.1",
            "0.9.6-rc.2",
            "0.9.6",
            "0.9.7-alpha.1",
            "1.0.0",
        ]
        codes = [module.version_code_from_semver(v) for v in ordered]
        self.assertEqual(codes, sorted(codes))
        self.assertEqual(len(codes), len(set(codes)))

        for bad in ("0.9", "1.2.3.4", "1.100.0", "1.0.100", "abc"):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    module.version_code_from_semver(bad)

    def test_read_workspace_version_ignores_other_sections(self):
        with tempfile.TemporaryDirectory() as tmp:
            cargo = Path(tmp) / "Cargo.toml"
            cargo.write_text(
                '[package]\nname = "root"\nversion = "9.9.9"\n\n'
                '[workspace.package]\nedition = "2024"\nversion = "0.9.6"\n\n'
                '[dependencies]\nserde = { version = "1" }\n',
                encoding="utf-8",
            )
            self.assertEqual(module.read_workspace_version(cargo), "0.9.6")

        ver_props = (
            module.DEFAULT_REPO_ROOT
            / "apps"
            / "papercraft-android"
            / "android"
            / "version.properties"
        )
        if ver_props.is_file():
            repo_version = module.read_workspace_version(
                module.DEFAULT_REPO_ROOT / "Cargo.toml"
            )
            prop_name, prop_code = module._read_version_properties(ver_props)
            self.assertEqual(repo_version, prop_name)
            self.assertEqual(module.version_code_from_semver(repo_version), prop_code)

    def test_inspect_apk_signing_blocks_and_reproducibility_guards(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            clean_signed = root / "clean-signed.apk"
            _make_synthetic_apk(
                clean_signed,
                signing_block_ids=(module.APK_V2_SCHEME_ID, module.APK_V3_SCHEME_ID),
            )
            res = module.inspect_apk(
                clean_signed, expected_abis=["arm64-v8a"], require_v2=True
            )
            self.assertEqual(res["errors"], [])
            self.assertTrue(res["signing"]["has_v2"])
            self.assertTrue(res["signing"]["has_v3"])

            with_play_block = root / "play-block.apk"
            _make_synthetic_apk(
                with_play_block,
                signing_block_ids=(
                    module.APK_V2_SCHEME_ID,
                    module.PLAY_DEPENDENCY_METADATA_ID,
                ),
            )
            res_play = module.inspect_apk(
                with_play_block, expected_abis=["arm64-v8a"], require_v2=True
            )
            self.assertTrue(
                any("0x504b4453" in err for err in res_play["errors"])
            )

            with_vcs = root / "vcs.apk"
            _make_synthetic_apk(
                with_vcs,
                include_vcs_info=True,
                signing_block_ids=(module.APK_V2_SCHEME_ID,),
            )
            res_vcs = module.inspect_apk(
                with_vcs, expected_abis=["arm64-v8a"], require_v2=True
            )
            self.assertTrue(
                any("version-control-info.textproto" in err for err in res_vcs["errors"])
            )

            missing_abi = root / "missing-abi.apk"
            _make_synthetic_apk(
                missing_abi,
                abis=("armeabi-v7a",),
                signing_block_ids=(module.APK_V2_SCHEME_ID,),
            )
            res_abi = module.inspect_apk(
                missing_abi, expected_abis=["arm64-v8a"], require_v2=True
            )
            self.assertTrue(any("arm64-v8a" in err for err in res_abi["errors"]))

            unsigned = root / "unsigned.apk"
            _make_synthetic_apk(unsigned, signing_block_ids=())
            res_unsigned_ok = module.inspect_apk(
                unsigned, expected_abis=["arm64-v8a"], require_v2=False
            )
            self.assertEqual(res_unsigned_ok["errors"], [])
            res_unsigned_fail = module.inspect_apk(
                unsigned, expected_abis=["arm64-v8a"], require_v2=True
            )
            self.assertTrue(res_unsigned_fail["errors"])

    def _create_valid_repo_fixture(self, root: Path) -> None:
        (root / "Cargo.toml").write_text(
            '[workspace.package]\nversion = "0.9.6"\n', encoding="utf-8"
        )
        ver_props = root / "apps" / "papercraft-android" / "android" / "version.properties"
        ver_props.parent.mkdir(parents=True, exist_ok=True)
        ver_props.write_text("VERSION_NAME=0.9.6\nVERSION_CODE=90699\n", encoding="utf-8")

        en_us = root / "fastlane" / "metadata" / "android" / "en-US"
        (en_us / "changelogs").mkdir(parents=True, exist_ok=True)
        (en_us / "title.txt").write_text("PaperCraft\n", encoding="utf-8")
        (en_us / "short_description.txt").write_text(
            "Local-first handwriting studio.\n", encoding="utf-8"
        )
        (en_us / "full_description.txt").write_text(
            "Pure-Rust notebook and handwriting studio.\n", encoding="utf-8"
        )
        (en_us / "changelogs" / "default.txt").write_text(
            "General improvements.\n", encoding="utf-8"
        )
        _make_png(en_us / "images" / "icon.png", 512, 512, color_type=6)
        _make_png(en_us / "images" / "featureGraphic.png", 1024, 500, color_type=6)
        _make_png(en_us / "images" / "phoneScreenshots" / "01_canvas.png", 1080, 1920)
        _make_png(en_us / "images" / "phoneScreenshots" / "02_library.png", 1080, 1920)

        obt = root / "distribution" / "android" / "obtainium" / "papercraft.obtainium.json"
        obt.parent.mkdir(parents=True, exist_ok=True)
        obt.write_text(
            json.dumps(
                {
                    "apps": [
                        {
                            "id": "ink.papercraft.app",
                            "url": "https://github.com/Alyx-Labs/papercraft",
                            "name": "PaperCraft",
                            "author": "Alyx Labs",
                            "additionalSettings": json.dumps(
                                {"apkFilterRegEx": r"^papercraft-.*\.apk$"}
                            ),
                        }
                    ]
                }
            ),
            encoding="utf-8",
        )

    def test_validate_metadata_catches_limits_mismatches_and_bad_images(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._create_valid_repo_fixture(root)

            errs, warns = module.validate_metadata(root, strict=True)
            self.assertEqual(errs, [])
            self.assertEqual(warns, [])

            en_us = root / "fastlane" / "metadata" / "android" / "en-US"
            (en_us / "title.txt").write_text("X" * 31, encoding="utf-8")
            (en_us / "short_description.txt").write_text("Y" * 81, encoding="utf-8")
            (en_us / "changelogs" / "90699.txt").write_text("Z" * 501, encoding="utf-8")
            _make_png(en_us / "images" / "featureGraphic.png", 800, 500)
            (
                root / "apps" / "papercraft-android" / "android" / "version.properties"
            ).write_text("VERSION_NAME=0.9.5\nVERSION_CODE=90599\n", encoding="utf-8")
            obt = (
                root
                / "distribution"
                / "android"
                / "obtainium"
                / "papercraft.obtainium.json"
            )
            obt.write_text(
                json.dumps(
                    {
                        "apps": [
                            {
                                "id": "ink.papercraft.app",
                                "url": "https://github.com/Alyx-Labs/papercraft",
                                "name": "PaperCraft",
                                "author": "Alyx Labs",
                                "additionalSettings": {"apkFilterRegEx": "abc"},
                            }
                        ]
                    }
                ),
                encoding="utf-8",
            )

            errs, _ = module.validate_metadata(root, strict=True)
            self.assertTrue(any("exceeds 30" in e for e in errs))
            self.assertTrue(any("exceeds 80" in e for e in errs))
            self.assertTrue(any("exceeds 500" in e for e in errs))
            self.assertTrue(any("1024x500" in e for e in errs))
            self.assertTrue(any("version.properties" in e for e in errs))
            self.assertTrue(any("JSON-encoded string" in e for e in errs))

    def test_generate_changelog_and_android_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._create_valid_repo_fixture(root)
            body = root / "release-notes.md"
            body.write_text(
                "## Features\n- Added stylus palm rejection\n\n"
                "## Improvements\n"
                + "\n".join(f"- Polish item number {i} for handwriting" for i in range(30)),
                encoding="utf-8",
            )
            whatsnew_dir = root / "whatsnew"
            code, text = module.generate_changelog(
                tag="v0.9.6",
                repo_root=root,
                body_file=body,
                write_fastlane=True,
                play_whatsnew_dir=whatsnew_dir,
            )
            self.assertEqual(code, 90699)
            self.assertLessEqual(len(text), 500)
            self.assertIn("Added stylus palm rejection", text)
            self.assertTrue((whatsnew_dir / "whatsnew-en-US").is_file())
            self.assertFalse((whatsnew_dir / "whatsnew-en-US.txt").exists())

            assets_dir = root / "assets"
            assets_dir.mkdir()
            signed_apk = assets_dir / "papercraft-0.9.6-android-arm64-v8a.apk"
            _make_synthetic_apk(signed_apk, signing_block_ids=(module.APK_V2_SCHEME_ID,))
            manifest = module.build_android_manifest(
                tag="v0.9.6",
                assets_dir=assets_dir,
                repo="Alyx-Labs/papercraft",
                signing_meta={"signed": True, "signing_cert_sha256": "a" * 64},
            )
            self.assertEqual(manifest["version_code"], 90699)
            self.assertTrue(manifest["signed"])
            self.assertIn("arm64-v8a", manifest["apks"])
            self.assertTrue(manifest["apks"]["arm64-v8a"]["signed"])

            unsigned_assets = root / "unsigned-assets"
            unsigned_assets.mkdir()
            unsigned_apk = (
                unsigned_assets / "papercraft-0.9.6-android-arm64-v8a-unsigned.apk"
            )
            _make_synthetic_apk(unsigned_apk, signing_block_ids=())
            manifest_unsigned = module.build_android_manifest(
                tag="v0.9.6",
                assets_dir=unsigned_assets,
                repo="Alyx-Labs/papercraft",
                signing_meta={"signed": False, "signing_cert_sha256": None},
            )
            self.assertFalse(manifest_unsigned["signed"])
            self.assertFalse(manifest_unsigned["apks"]["arm64-v8a"]["signed"])

    def test_version_validation_blocks_github_output_injection_and_accepts_valid_build_metadata(self):
        import os
        from unittest.mock import patch

        self.assertEqual(module.version_code_from_semver("0.9.6+build.1"), 90699)
        self.assertEqual(module.version_code_from_semver("0.9.6-rc.1+sha.abc123"), 90681)

        bad_inputs = (
            "0.9.6+1\nabis=evil",
            "0.9.6-rc.1\r\nfoo=bar",
            "0.9.6-dev bad",
            "0.9.6+",
            "0.9.6-",
            "0.9.6+build..1",
            "0.9.6-rc..1",
        )
        for bad in bad_inputs:
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    module.version_code_from_semver(bad)

        with tempfile.TemporaryDirectory() as tmp:
            gh_out = Path(tmp) / "github_output.txt"
            with patch.dict(os.environ, {"GITHUB_OUTPUT": str(gh_out)}):
                rc = module.main(["version-info", "--tag", "v0.9.6+build.7", "--format", "github-output"])
                self.assertEqual(rc, 0)
                text = gh_out.read_text(encoding="utf-8")
                self.assertIn("version=0.9.6+build.7\n", text)
                self.assertIn("version_code=90699\n", text)

                with self.assertRaises(ValueError):
                    module.main(["version-info", "--tag", "v0.9.6+1\nabis=evil", "--format", "github-output"])


if __name__ == "__main__":
    unittest.main()

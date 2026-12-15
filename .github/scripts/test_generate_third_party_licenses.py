import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("generate_third_party_licenses.py")
spec = importlib.util.spec_from_file_location("generate_third_party_licenses", SCRIPT)
if spec is None or spec.loader is None:
    raise RuntimeError(f"Unable to load {SCRIPT}")
module = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = module
spec.loader.exec_module(module)


class GenerateThirdPartyLicensesTests(unittest.TestCase):
    def test_license_expression_evaluator_handles_and_or_with_and_slashes(self):
        allowed = {"MIT", "Apache-2.0", "OFL-1.1", "Ubuntu-font-1.0", "BSL-1.0"}
        self.assertTrue(module.is_license_expression_allowed("MIT OR Apache-2.0", allowed))
        self.assertTrue(module.is_license_expression_allowed("Apache-2.0/MIT", allowed))
        self.assertTrue(
            module.is_license_expression_allowed(
                "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT", allowed
            )
        )
        self.assertTrue(
            module.is_license_expression_allowed("Apache-2.0 OR GPL-2.0-only", allowed)
        )
        self.assertTrue(
            module.is_license_expression_allowed(
                "(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0", allowed
            )
        )
        self.assertFalse(module.is_license_expression_allowed("GPL-3.0-only", allowed))
        self.assertFalse(
            module.is_license_expression_allowed("MIT AND Proprietary-1.0", allowed)
        )

    def test_generate_and_check_end_to_end_with_synthetic_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            reg = root / "reg"
            (root / "crates" / "demo").mkdir(parents=True)
            (root / "apps" / "papercraft-android" / "android" / "app").mkdir(parents=True)
            (reg / "ratex-parser-0.1.16").mkdir(parents=True)
            (reg / "bad-crate-1.0.0").mkdir(parents=True)

            (root / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["crates/*"]\n[workspace.dependencies]\nratex-parser = "0.1"\n',
                encoding="utf-8",
            )
            (root / "crates" / "demo" / "Cargo.toml").write_text(
                '[package]\nname = "demo"\nversion = "0.1.0"\n[dependencies]\nratex-parser.workspace = true\n',
                encoding="utf-8",
            )
            (
                root
                / "apps"
                / "papercraft-android"
                / "android"
                / "app"
                / "build.gradle.kts"
            ).write_text(
                'dependencies {\n    implementation("androidx.appcompat:appcompat:1.7.0")\n}\n',
                encoding="utf-8",
            )
            (root / "deny.toml").write_text(
                '[licenses]\nallow = ["MIT", "Apache-2.0"]\n',
                encoding="utf-8",
            )
            (root / "Cargo.lock").write_text(
                '[[package]]\nname = "demo"\nversion = "0.1.0"\n\n'
                '[[package]]\nname = "ratex-parser"\nversion = "0.1.16"\n'
                'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
                encoding="utf-8",
            )
            (reg / "ratex-parser-0.1.16" / "Cargo.toml").write_text(
                '[package]\nname = "ratex-parser"\nversion = "0.1.16"\n'
                'license = "MIT"\nrepository = "https://github.com/erweixin/RaTeX"\n',
                encoding="utf-8",
            )

            content, errors = module.generate_for_repo(
                root,
                registry_src_dirs=[reg],
                allow_cargo_metadata=False,
            )
            self.assertEqual(errors, [])
            self.assertIn("`ratex-parser` | `0.1.16` | `MIT`", content)
            self.assertIn("`androidx.appcompat:appcompat` | `1.7.0` | `Apache-2.0`", content)

            out_file = root / "THIRD-PARTY-LICENSES.md"
            out_file.write_text(content, encoding="utf-8", newline="\n")
            self.assertEqual(out_file.read_text(encoding="utf-8"), content)

            # Disallowed license triggers compliance error.
            (root / "Cargo.lock").write_text(
                '[[package]]\nname = "bad-crate"\nversion = "1.0.0"\n'
                'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
                encoding="utf-8",
            )
            (reg / "bad-crate-1.0.0" / "Cargo.toml").write_text(
                '[package]\nname = "bad-crate"\nversion = "1.0.0"\nlicense = "GPL-3.0-only"\n',
                encoding="utf-8",
            )
            _, bad_errors = module.generate_for_repo(
                root,
                registry_src_dirs=[reg],
                allow_cargo_metadata=False,
            )
            self.assertEqual(len(bad_errors), 1)
            self.assertIn("bad-crate", bad_errors[0])


if __name__ == "__main__":
    unittest.main()

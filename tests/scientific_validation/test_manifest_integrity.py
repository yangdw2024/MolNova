"""Integrity & version-sync checks for the MolNova Scientific Validation Suite.

Runs with Python stdlib unittest (zero external dependencies) across Linux,
macOS, and Windows in CI.
"""

from __future__ import annotations

import json
import re
import unittest
from pathlib import Path

SUITE_DIR = Path(__file__).resolve().parent
REPO_ROOT = SUITE_DIR.parent.parent
FIXTURES_DIR = REPO_ROOT / "tests" / "fixtures"
MANIFEST_PATH = SUITE_DIR / "expected_manifest.json"
MAX_FIXTURE_BYTES = 2 * 1024 * 1024  # 2 MiB repository guardrail


class ValidationSuiteIntegrityTest(unittest.TestCase):
    def test_manifest_and_fixtures_present_and_compact(self) -> None:
        self.assertTrue(MANIFEST_PATH.is_file(), f"Missing {MANIFEST_PATH}")
        data = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
        self.assertIsInstance(data, dict)
        self.assertGreaterEqual(len(data), 10, "Expected >= 10 golden benchmark fixtures")

        total_bytes = 0
        for rel_path, spec in data.items():
            fpath = FIXTURES_DIR / rel_path
            self.assertTrue(fpath.is_file(), f"Missing fixture: tests/fixtures/{rel_path}")
            size = fpath.stat().st_size
            self.assertGreater(size, 0, f"Empty fixture: {rel_path}")
            self.assertLess(
                size,
                MAX_FIXTURE_BYTES,
                f"Fixture exceeds 2 MiB Git guardrail: {rel_path} ({size} bytes)",
            )
            self.assertIn("expected_atoms", spec)
            self.assertIn("category", spec)
            total_bytes += size

        self.assertLess(
            total_bytes,
            4 * 1024 * 1024,
            f"Total fixture suite unexpectedly large: {total_bytes} bytes",
        )

    def test_all_versions_synchronized(self) -> None:
        cargo_toml = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        about_rs = (REPO_ROOT / "crates" / "molnova-app" / "src" / "about.rs").read_text(
            encoding="utf-8"
        )
        pyproject = (REPO_ROOT / "packaging" / "pypi" / "pyproject.toml").read_text(
            encoding="utf-8"
        )
        py_init = (REPO_ROOT / "packaging" / "pypi" / "src" / "molnova" / "__init__.py").read_text(
            encoding="utf-8"
        )
        py_cli = (REPO_ROOT / "packaging" / "pypi" / "src" / "molnova" / "cli.py").read_text(
            encoding="utf-8"
        )
        npm_pkg = json.loads(
            (REPO_ROOT / "packaging" / "npm" / "package.json").read_text(encoding="utf-8")
        )
        npm_js = (REPO_ROOT / "packaging" / "npm" / "index.js").read_text(encoding="utf-8")
        iss = (REPO_ROOT / "packaging" / "installer.iss").read_text(encoding="utf-8")
        cff = (REPO_ROOT / "CITATION.cff").read_text(encoding="utf-8")
        brand = json.loads(
            (REPO_ROOT / "assets" / "branding" / "BRAND_MANIFEST.json").read_text(encoding="utf-8")
        )

        m_cargo = re.search(r'^version\s*=\s*"([^"]+)"', cargo_toml, re.M)
        self.assertIsNotNone(m_cargo)
        expected = m_cargo.group(1)

        self.assertEqual(
            re.search(r'^semver\s*=\s*"([^"]+)"', cargo_toml, re.M).group(1), expected
        )
        self.assertEqual(
            re.search(r'^pub const PRODUCT_SEMVER: &str = "([^"]+)";', about_rs, re.M).group(1),
            expected,
        )
        self.assertEqual(
            re.search(r'^version\s*=\s*"([^"]+)"', pyproject, re.M).group(1), expected
        )
        self.assertEqual(
            re.search(r'^__version__\s*=\s*"([^"]+)"', py_init, re.M).group(1), expected
        )
        self.assertEqual(
            re.search(r'^VERSION\s*=\s*"([^"]+)"', py_cli, re.M).group(1), expected
        )
        self.assertEqual(npm_pkg["version"], expected)
        self.assertEqual(
            re.search(r'^const VERSION\s*=\s*"([^"]+)";', npm_js, re.M).group(1), expected
        )
        self.assertEqual(
            re.search(r'#define MyAppVersion "([^"]+)"', iss).group(1), expected
        )
        self.assertEqual(
            re.search(r'^version:\s*"?([^\s"]+)"?', cff, re.M).group(1), expected
        )
        self.assertEqual(brand["semver"], expected)


if __name__ == "__main__":
    unittest.main()

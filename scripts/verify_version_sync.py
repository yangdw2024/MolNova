#!/usr/bin/env python3
"""Verify full-chain SemVer synchronization across MolNova manifests and launchers."""

from __future__ import annotations

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def read_text(rel: str) -> str:
    return (ROOT / rel).read_text(encoding="utf-8")


def extract_regex(rel: str, pattern: str) -> str | None:
    m = re.search(pattern, read_text(rel), flags=re.MULTILINE)
    return m.group(1) if m else None


def main() -> int:
    versions: dict[str, str | None] = {
        "Cargo.toml [workspace.package]": extract_regex(
            "Cargo.toml", r'^version\s*=\s*"([^"]+)"'
        ),
        "Cargo.toml [metadata.semver]": extract_regex(
            "Cargo.toml", r'^semver\s*=\s*"([^"]+)"'
        ),
        "packaging/pypi/pyproject.toml": extract_regex(
            "packaging/pypi/pyproject.toml", r'^version\s*=\s*"([^"]+)"'
        ),
        "packaging/pypi/src/molnova/__init__.py": extract_regex(
            "packaging/pypi/src/molnova/__init__.py", r'^__version__\s*=\s*"([^"]+)"'
        ),
        "packaging/pypi/src/molnova/cli.py": extract_regex(
            "packaging/pypi/src/molnova/cli.py", r'^VERSION\s*=\s*"([^"]+)"'
        ),
        "packaging/npm/package.json": json.loads(read_text("packaging/npm/package.json")).get(
            "version"
        ),
        "packaging/npm/index.js": extract_regex(
            "packaging/npm/index.js", r'^const VERSION\s*=\s*"([^"]+)";'
        ),
        "packaging/installer.iss": extract_regex(
            "packaging/installer.iss", r'#define MyAppVersion "([^"]+)"'
        ),
        "CITATION.cff": extract_regex("CITATION.cff", r'^version:\s*"?([^\s"]+)"?'),
        "about.rs PRODUCT_SEMVER": extract_regex(
            "crates/molnova-app/src/about.rs", r'^pub const PRODUCT_SEMVER: &str = "([^"]+)";'
        ),
        "BRAND_MANIFEST.json": json.loads(read_text("assets/branding/BRAND_MANIFEST.json")).get(
            "semver"
        ),
    }

    expected = versions["Cargo.toml [workspace.package]"]
    print(f"Expected workspace version: {expected}")
    mismatches = []
    for k, v in versions.items():
        mark = "OK" if v == expected and v is not None else "MISMATCH"
        print(f"  [{mark:8}] {k}: {v}")
        if mark != "OK":
            mismatches.append((k, v))

    if mismatches:
        print(f"\nFAIL: {len(mismatches)} version mismatch(es) detected.", file=sys.stderr)
        return 1
    print("\nPASS: All 9 version declarations are synchronized.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

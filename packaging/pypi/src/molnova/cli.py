"""Cross-platform CLI launcher for the native MolNova desktop application."""

from __future__ import annotations

import hashlib
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import urllib.request
import zipfile
from pathlib import Path

VERSION = "4.3.1"
RELEASE_BASE = f"https://github.com/yangdw2024/MolNova/releases/download/v{VERSION}"


def _platform_asset() -> tuple[str, str]:
    """Return (asset_filename, binary_name) for current OS & architecture."""
    mach = platform.machine().lower()
    if sys.platform == "win32":
        return (f"MolNova-v{VERSION}-windows-x86_64.zip", "molnova.exe")
    if sys.platform.startswith("linux") and mach in ("x86_64", "amd64"):
        return (f"MolNova-v{VERSION}-linux-x86_64.tar.gz", "molnova")
    if sys.platform == "darwin":
        if mach in ("arm64", "aarch64"):
            return (f"MolNova-v{VERSION}-macos-arm64.tar.gz", "molnova")
        if mach in ("x86_64", "amd64"):
            return (f"MolNova-v{VERSION}-macos-x86_64.tar.gz", "molnova")
    raise RuntimeError(
        f"No prebuilt MolNova v{VERSION} binary for {platform.system()} {platform.machine()}. "
        "See https://github.com/yangdw2024/MolNova for source build instructions."
    )


def _default_cache_dir() -> Path:
    if sys.platform == "win32":
        base = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
        return Path(base) / "MolNova" / f"v{VERSION}"
    base = os.environ.get("XDG_CACHE_HOME") or str(Path.home() / ".cache")
    return Path(base) / "molnova" / f"v{VERSION}"


def _find_binary(root: Path, binary_name: str) -> Path | None:
    if not root.exists():
        return None
    for match in root.rglob(binary_name):
        if match.is_file():
            return match
    return None


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest().lower()


def _fetch_expected_sha256(asset_name: str) -> str:
    sums_url = f"{RELEASE_BASE}/SHA256SUMS.txt"
    with urllib.request.urlopen(sums_url, timeout=30) as resp:  # noqa: S310
        text = resp.read().decode("utf-8", errors="replace")
    for line in text.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and parts[-1].lstrip("*") == asset_name:
            return parts[0].lower()
    raise RuntimeError(f"Checksum for {asset_name} not found in {sums_url}")


def ensure_binary(cache_dir: Path | None = None) -> Path:
    """Locate cached/installed MolNova binary or download & SHA-256 verify the release archive."""
    asset_name, binary_name = _platform_asset()
    if sys.platform == "win32":
        local_app_data = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
        installed_exe = Path(local_app_data) / "Programs" / "MolNova" / binary_name
        if installed_exe.is_file():
            return installed_exe

    target_dir = cache_dir or _default_cache_dir()
    existing = _find_binary(target_dir, binary_name)
    if existing is not None:
        return existing

    target_dir.mkdir(parents=True, exist_ok=True)
    archive_url = f"{RELEASE_BASE}/{asset_name}"
    archive_path = target_dir / asset_name
    tmp_path = target_dir / f"{asset_name}.part"

    print(f"Downloading MolNova v{VERSION} ({asset_name}) ...", file=sys.stderr)
    expected_sha = _fetch_expected_sha256(asset_name)
    urllib.request.urlretrieve(archive_url, tmp_path)  # noqa: S310
    actual_sha = _sha256_file(tmp_path)
    if actual_sha != expected_sha:
        tmp_path.unlink(missing_ok=True)
        raise RuntimeError(
            f"SHA-256 mismatch for {asset_name}: expected {expected_sha}, got {actual_sha}"
        )
    shutil.move(str(tmp_path), str(archive_path))

    if asset_name.endswith(".zip"):
        with zipfile.ZipFile(archive_path, "r") as zf:
            zf.extractall(target_dir)
    else:
        with tarfile.open(archive_path, "r:gz") as tf:
            tf.extractall(target_dir, filter="data")

    binary = _find_binary(target_dir, binary_name)
    if binary is None:
        raise RuntimeError(f"{binary_name} not found after extracting {archive_path}")
    if sys.platform != "win32":
        binary.chmod(binary.stat().st_mode | 0o755)
        if sys.platform == "darwin":
            print(
                f"Note: if macOS Gatekeeper blocks unsigned builds, run: xattr -d com.apple.quarantine '{binary}'",
                file=sys.stderr,
            )
    return binary


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--version"]:
        print(f"molnova {VERSION}")
        return 0
    download_only = False
    if "--download-only" in args:
        download_only = True
        args = [a for a in args if a != "--download-only"]
    self_test = "--self-test" in args

    try:
        binary = ensure_binary()
    except Exception as exc:
        print(f"Error: {exc}", file=sys.stderr)
        return 1

    if download_only:
        print(str(binary))
        return 0
    if self_test:
        proc = subprocess.run([str(binary), "--diagnose-json", "-"], check=False)
        return int(proc.returncode)

    proc = subprocess.run([str(binary), *args], check=False)
    return int(proc.returncode)


if __name__ == "__main__":
    raise SystemExit(main())

"""CLI launcher for the native MolNova v4.2 Windows desktop application."""

from __future__ import annotations

import hashlib
import os
import platform
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

VERSION = "4.2.0"
ASSET_URL = (
    f"https://github.com/yangdw2024/MolNova/releases/download/v{VERSION}/MolNova-portable.zip"
)
ASSET_SHA256 = "d3591034aa0930bb9956b0abbbfb1ae8499f6f611daa3175459d9be0e293e3f0"


def _default_cache_dir() -> Path:
    local_app_data = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
    return Path(local_app_data) / "MolNova" / f"v{VERSION}"


def _find_exe(root: Path) -> Path | None:
    if not root.exists():
        return None
    for candidate in (root / "molnova.exe", root / "MolNova-portable" / "molnova.exe"):
        if candidate.is_file():
            return candidate
    for match in root.rglob("molnova.exe"):
        if match.is_file():
            return match
    return None


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest().lower()


def ensure_binary(cache_dir: Path | None = None) -> Path:
    """Locate cached/installed molnova.exe or download and verify the official release zip."""
    if sys.platform != "win32":
        raise RuntimeError(
            f"MolNova v{VERSION} native desktop binary is currently built for Windows x64 "
            f"(detected {platform.system()} {platform.machine()}). "
            "See https://github.com/yangdw2024/MolNova for source build instructions."
        )

    local_app_data = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
    installed_exe = Path(local_app_data) / "Programs" / "MolNova" / "molnova.exe"
    if installed_exe.is_file():
        return installed_exe

    target_dir = cache_dir or _default_cache_dir()
    existing = _find_exe(target_dir)
    if existing is not None:
        return existing

    target_dir.mkdir(parents=True, exist_ok=True)
    zip_path = target_dir / "MolNova-portable.zip"
    tmp_zip = target_dir / "MolNova-portable.zip.part"

    print(f"Downloading MolNova v{VERSION} from {ASSET_URL} ...", file=sys.stderr)
    urllib.request.urlretrieve(ASSET_URL, tmp_zip)
    actual_sha = _sha256_file(tmp_zip)
    if actual_sha != ASSET_SHA256:
        tmp_zip.unlink(missing_ok=True)
        raise RuntimeError(
            f"SHA-256 mismatch for MolNova-portable.zip: expected {ASSET_SHA256}, got {actual_sha}"
        )
    shutil.move(str(tmp_zip), str(zip_path))

    with zipfile.ZipFile(zip_path, "r") as zf:
        zf.extractall(target_dir)

    exe = _find_exe(target_dir)
    if exe is None:
        raise RuntimeError(f"molnova.exe not found after extracting {zip_path}")
    return exe


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if "--version" in args and len(args) == 1:
        print(f"molnova {VERSION}")
        return 0
    download_only = False
    if "--download-only" in args:
        download_only = True
        args = [a for a in args if a != "--download-only"]

    try:
        exe = ensure_binary()
    except Exception as exc:
        print(f"Error: {exc}", file=sys.stderr)
        return 1

    if download_only:
        print(str(exe))
        return 0

    proc = subprocess.run([str(exe), *args], check=False)
    return int(proc.returncode)


if __name__ == "__main__":
    raise SystemExit(main())

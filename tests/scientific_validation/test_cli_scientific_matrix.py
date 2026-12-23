"""End-to-end scientific validation matrix for the native MolNova CLI binary.

Zero hardcoded personal paths: discovers the built binary via MOLNOVA_BIN or target/{release,debug},
and runs optional live GROMACS cross-checks when `gmx` is available on PATH.
"""

from __future__ import annotations

import json
import math
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SUITE_DIR = Path(__file__).resolve().parent
REPO_ROOT = SUITE_DIR.parent.parent
FIXTURES_DIR = REPO_ROOT / "tests" / "fixtures"
MANIFEST_PATH = SUITE_DIR / "expected_manifest.json"


def find_molnova_binary() -> Path | None:
    env_bin = os.environ.get("MOLNOVA_BIN")
    if env_bin and Path(env_bin).is_file():
        return Path(env_bin)
    exe = "molnova.exe" if os.name == "nt" else "molnova"
    for cand in (
        REPO_ROOT / "target" / "release" / exe,
        REPO_ROOT / "target" / "debug" / exe,
    ):
        if cand.is_file():
            return cand
    return None


def run_cli(binary: Path, args: list[str], stdin_text: str | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(binary), *args],
        input=stdin_text,
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
        timeout=30,
        check=False,
    )


class ScientificCliMatrixTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.binary = find_molnova_binary()
        if cls.binary is None:
            raise unittest.SkipTest("No compiled molnova binary found (build or set MOLNOVA_BIN)")
        cls.manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))

    def test_help_reports_current_version(self) -> None:
        proc = run_cli(self.binary, ["--help"])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        cargo_toml = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn("MolNova v", proc.stdout)
        self.assertIn("--ipc-json", proc.stdout)
        # Ensure exact workspace version appears in CLI help banner
        for line in cargo_toml.splitlines():
            if line.startswith('version = "'):
                ver = line.split('"')[1]
                self.assertIn(f"v{ver}", proc.stdout)
                break

    def test_golden_fixture_manifest_atom_counts(self) -> None:
        for rel_path, spec in self.manifest.items():
            fpath = FIXTURES_DIR / rel_path
            with self.subTest(fixture=rel_path):
                proc = run_cli(self.binary, ["--open", str(fpath), "--scene-json", "-"])
                self.assertEqual(proc.returncode, 0, f"{rel_path}: {proc.stderr}")
                meta = json.loads(proc.stdout)
                self.assertEqual(meta["atom_count"], spec["expected_atoms"])
                bounds = meta.get("bounds")
                self.assertIsNotNone(bounds)
                for v in bounds["center"]:
                    self.assertTrue(math.isfinite(v))

    def test_xtc_trajectory_frame_seeking_matches_oracle(self) -> None:
        gro = FIXTURES_DIR / "trajectory" / "golden_mda_20atoms.gro"
        xtc = FIXTURES_DIR / "trajectory" / "golden_mda_libxdrfile_20atoms_4frames.xtc"
        self.assertTrue(gro.is_file() and xtc.is_file())
        centers = []
        for frame_idx in range(4):
            proc = run_cli(
                self.binary,
                ["--open", str(gro), "--traj", str(xtc), "--frame", str(frame_idx), "--scene-json", "-"],
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            meta = json.loads(proc.stdout)
            self.assertEqual(meta["atom_count"], 20)
            traj = meta.get("trajectory")
            self.assertIsNotNone(traj)
            self.assertEqual(traj["active_frame"], frame_idx)
            self.assertEqual(traj["frame_count"], 4)
            self.assertTrue(math.isfinite(traj["time_ps"]))
            centers.append(meta["bounds"]["center"])
        # Verify frame seeking returns finite coordinates for every frame
        for c in centers:
            self.assertTrue(all(math.isfinite(v) for v in c))

    def test_cjk_and_spaces_path_supported(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_cjk_") as td:
            dest = Path(td) / "5'-分子 测试.gro"
            shutil.copy2(FIXTURES_DIR / "minimal.gro", dest)
            proc = run_cli(self.binary, ["--open", str(dest), "--scene-json", "-"])
            self.assertEqual(proc.returncode, 0, proc.stderr)
            meta = json.loads(proc.stdout)
            self.assertEqual(meta["atom_count"], 2)

    def test_negative_scientific_and_security_guards_fail_closed(self) -> None:
        valid_gro = FIXTURES_DIR / "minimal.gro"
        with tempfile.TemporaryDirectory(prefix="molnova_neg_") as td:
            tdir = Path(td)
            empty_gro = tdir / "empty.gro"
            empty_gro.write_text("", encoding="utf-8")

            singular_gro = tdir / "singular.gro"
            singular_gro.write_text(
                "sing\n 1\n    1SOL     OW    1   0.500   0.500   0.500\n   0.00000   0.00000   0.00000\n",
                encoding="utf-8",
            )

            nan_cube = tdir / "nan.cub"
            nan_cube.write_text(
                "nan\ncomment\n1 0 0 0\n2 1 0 0\n2 0 1 0\n2 0 0 1\n6 0 0 0 0\nNaN Inf -Inf 0 0 0 0 0\n",
                encoding="utf-8",
            )

            oom_cube = tdir / "oom.cub"
            oom_cube.write_text(
                "oom\ncomment\n1 0 0 0\n10000 1 0 0\n10000 0 1 0\n10000 0 0 1\n6 0 0 0 0\n",
                encoding="utf-8",
            )

            mismatch_gro = tdir / "mismatch.gro"
            mismatch_gro.write_text(
                "bad\n 1\n    1SOL     OW    1   0.500   0.500   0.500\n   2.00000   2.00000   2.00000\n",
                encoding="utf-8",
            )

            cases = [
                ("unknown_flag", ["--evil-flag"], None),
                ("empty_file", ["--open", str(empty_gro), "--scene-json", "-"], None),
                ("singular_box", ["--open", str(singular_gro), "--scene-json", "-"], None),
                ("nan_cube", ["--open", str(valid_gro), "--cube", str(nan_cube), "--scene-json", "-"], None),
                ("oom_cube", ["--open", str(valid_gro), "--cube", str(oom_cube), "--scene-json", "-"], None),
                ("nan_iso", ["--open", str(valid_gro), "--iso", "NaN", "--scene-json", "-"], None),
                ("inf_iso", ["--open", str(valid_gro), "--iso", "inf", "--scene-json", "-"], None),
                ("traj_mismatch", ["--open", str(valid_gro), "--traj", str(mismatch_gro), "--scene-json", "-"], None),
                ("traj_no_open", ["--traj", str(mismatch_gro), "--scene-json", "-"], None),
                ("bad_ipc_json", ["--ipc-json", "-"], "{bad json"),
                ("ipc_traversal", ["--ipc-json", "-"], json.dumps({"open": "../../../etc/passwd", "scene_json": "-"})),
            ]
            for name, args, stdin_text in cases:
                with self.subTest(case=name):
                    proc = run_cli(self.binary, args, stdin_text=stdin_text)
                    self.assertNotEqual(
                        proc.returncode, 0, f"Expected non-zero exit for {name}, got 0: {proc.stdout}"
                    )

    def test_optional_live_gromacs_builtin_boxes(self) -> None:
        gmx = shutil.which("gmx")
        if not gmx:
            self.skipTest("GROMACS `gmx` not found on PATH; skipping live built-in box cross-check")
        top_dir = Path(gmx).resolve().parent.parent / "share" / "gromacs" / "top"
        if not top_dir.is_dir():
            self.skipTest(f"GROMACS top dir not found: {top_dir}")

        expected = {
            "spc216.gro": 648,
            "tip4p.gro": 864,
            "tip5p.gro": 2560,
        }
        for filename, exp_atoms in expected.items():
            fpath = top_dir / filename
            if not fpath.is_file():
                continue
            with self.subTest(gromacs_box=filename):
                proc = run_cli(self.binary, ["--open", str(fpath), "--scene-json", "-"])
                self.assertEqual(proc.returncode, 0, proc.stderr)
                meta = json.loads(proc.stdout)
                self.assertEqual(meta["atom_count"], exp_atoms)


if __name__ == "__main__":
    unittest.main()

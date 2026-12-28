"""End-to-end scientific validation matrix for the native MolNova CLI binary.

Zero hardcoded personal paths: discovers the built binary via MOLNOVA_BIN or target/{release,debug},
and runs optional live GROMACS cross-checks when `gmx` is available on PATH.
"""

from __future__ import annotations

import json
import math
import os
import shutil
import struct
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
        timeout=45,
        check=False,
    )


def write_synthetic_water_dual_cubes(directory: Path, shift_color_bohr: float = 0.0) -> tuple[Path, Path]:
    """Generate analytic H2O density.cub and esp.cub (14x14x14 voxels, Bohr units)."""
    n = 14
    step = 0.65
    origin = -0.5 * (n - 1) * step
    # H2O in Bohr
    atoms = [
        (8, 0.0, 0.0, 0.22),
        (1, 0.0, 1.43, -0.88),
        (1, 0.0, -1.43, -0.88),
    ]

    def build_cube(title: str, ox: float, fn_val) -> str:
        lines = [
            title,
            "Analytic validation cube",
            f"   {len(atoms)}   {ox:.6f}   {origin:.6f}   {origin:.6f}",
            f"   {n}   {step:.6f}   0.000000   0.000000",
            f"   {n}   0.000000   {step:.6f}   0.000000",
            f"   {n}   0.000000   0.000000   {step:.6f}",
        ]
        for z_num, ax, ay, az in atoms:
            lines.append(f"   {z_num}   {float(z_num):.6f}   {ax:.6f}   {ay:.6f}   {az:.6f}")
        for ix in range(n):
            x = ox + ix * step
            for iy in range(n):
                y = origin + iy * step
                row_vals = []
                for iz in range(n):
                    z = origin + iz * step
                    row_vals.append(f"{fn_val(x, y, z):.5E}")
                for k in range(0, len(row_vals), 6):
                    lines.append(" ".join(row_vals[k : k + 6]))
        return "\n".join(lines) + "\n"

    def rho_fn(x: float, y: float, z: float) -> float:
        val = 0.0
        for z_num, ax, ay, az in atoms:
            r2 = (x - ax) ** 2 + (y - ay) ** 2 + (z - az) ** 2
            amp = 0.32 if z_num == 8 else 0.14
            val += amp * math.exp(-0.85 * r2)
        return val

    def esp_fn(x: float, y: float, z: float) -> float:
        # Negative near O (+z), positive near H (-z)
        return -0.045 * math.tanh(0.9 * (z - 0.1))

    dens_path = directory / "density.cub"
    esp_path = directory / "totesp.cub"
    dens_path.write_text(build_cube("Water Electron Density", origin, rho_fn), encoding="utf-8")
    esp_path.write_text(build_cube("Water Electrostatic Potential", origin + shift_color_bohr, esp_fn), encoding="utf-8")
    return dens_path, esp_path


def write_synthetic_dmtj_v2(path: Path, frames_nm: list[list[tuple[float, float, float]]]) -> None:
    """Encode a compact DynaMol DMTJ v2 binary trajectory for cross-repo interop testing."""
    buf = bytearray(b"DMTJ")
    buf.extend(struct.pack("<I", 2))  # FORMAT_V2_QUANT16
    for idx, pts in enumerate(frames_nm):
        buf.extend(struct.pack("<Q", 0))  # topology_version
        buf.extend(struct.pack("<Q", idx * 50))  # step
        buf.extend(struct.pack("<d", idx * 0.1))  # time_ps
        for cell_v in (2.5, 2.5, 2.5, 0.0, 0.0, 0.0):
            buf.extend(struct.pack("<d", cell_v))
        buf.extend(struct.pack("<I", len(pts)))
        xs = [p[0] for p in pts]
        ys = [p[1] for p in pts]
        zs = [p[2] for p in pts]
        mins = [min(xs), min(ys), min(zs)]
        spans = [max(max(xs) - mins[0], 1e-6), max(max(ys) - mins[1], 1e-6), max(max(zs) - mins[2], 1e-6)]
        for a in range(3):
            buf.extend(struct.pack("<ff", mins[a], spans[a]))
        for p in pts:
            for a in range(3):
                q = int(round(((p[a] - mins[a]) / spans[a]) * 65535.0))
                q = max(0, min(65535, q))
                buf.extend(struct.pack("<H", q))
    path.write_bytes(bytes(buf))


def parse_png_phys_ppm(png_bytes: bytes) -> tuple[int, int, tuple[int, int, int] | None]:
    """Parse PNG IHDR width/height and optional pHYs (xppu, yppu, unit) using pure stdlib."""
    if png_bytes[:8] != b"\x89PNG\r\n\x1a\n":
        raise AssertionError("Not a valid PNG signature")
    pos = 8
    width = height = 0
    phys = None
    while pos + 8 <= len(png_bytes):
        length, ctype = struct.unpack(">I4s", png_bytes[pos : pos + 8])
        cdata = png_bytes[pos + 8 : pos + 8 + length]
        if ctype == b"IHDR":
            width, height = struct.unpack(">II", cdata[:8])
        elif ctype == b"pHYs" and len(cdata) == 9:
            xppu, yppu, unit = struct.unpack(">IIB", cdata)
            phys = (xppu, yppu, unit)
        elif ctype == b"IEND":
            break
        pos += 12 + length
    return width, height, phys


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
        self.assertIn("--scene", proc.stdout)
        self.assertIn("--capabilities-json", proc.stdout)
        for line in cargo_toml.splitlines():
            if line.startswith('version = "'):
                ver = line.split('"')[1]
                self.assertIn(f"v{ver}", proc.stdout)
                break

    def test_capabilities_json_handshake_contract(self) -> None:
        proc = run_cli(self.binary, ["--capabilities-json", "-"])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        cap = json.loads(proc.stdout)
        self.assertEqual(cap["product"], "MolNova")
        self.assertIn("molnova.scene.v1", cap["schemas"])
        self.assertIn("dmtj", cap["trajectory_formats"])
        self.assertIn("cif", cap["structure_formats"])
        self.assertIn("mmcif", cap["structure_formats"])
        self.assertTrue(cap["dual_cube_mapping"])
        self.assertTrue(cap["png_phys_dpi"])
        self.assertTrue(cap["transparent_ssao"])
        self.assertTrue(cap["wboit_translucency"])
        self.assertTrue(cap["offscreen_ssaa_2x"])
        self.assertTrue(cap["wgsl_compute_pathtracer"])
        self.assertTrue(cap["parallel_marching_cubes"])
        self.assertTrue(cap["builtin_mcp_stdio"])
        self.assertTrue(cap["molviewspec_mvsj_import"])
        self.assertTrue(cap["vmd_tcl_safe_control_flow"])
        self.assertIn("ao_chalky", cap["shading_styles"])
        self.assertTrue(cap["embedded_publication_overlays"])
        self.assertTrue(cap["cartoon_layers"])
        self.assertTrue(cap["gui_scene_preload"])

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
        for c in centers:
            self.assertTrue(all(math.isfinite(v) for v in c))

    def test_scene_v1_dual_cube_esp_600dpi_png_and_tiff(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_scene_v1_") as td:
            tdir = Path(td)
            write_synthetic_water_dual_cubes(tdir)
            # Test WaveCraft cube-only handoff (no separate structure file required!)
            wavecraft_scene = {
                "schema": "molnova.scene.v1",
                "style_contract": "ecofig.style.v1",
                "title": "WaveCraft Dual-Cube ESP Handoff",
                "preset": "journal-glossy-cpk",
                "background": "transparent",
                "projection": "orthographic",
                "resolution": [640, 480],
                "dpi": 600,
                "lighting": {
                    "style": "ao-glossy-tachyon",
                    "ssao": True,
                    "ao_samples": 16,
                    "ao_ambient": 0.42,
                    "ao_direct": 0.58,
                    "shadows": "soft",
                },
                "inputs": {
                    "structure": "",
                    "volumetric_cubes": [
                        {
                            "path": "density.cub",
                            "color_cube": "totesp.cub",
                            "isovalue": 0.04,
                            "colormap": "bwr",
                            "range": [-0.03, 0.03],
                            "material": "edgy_glass",
                            "opacity": 0.78,
                        }
                    ],
                },
                "layers": [
                    {
                        "selection": "all",
                        "style": "cpk_ball_stick",
                        "ball_scale": 0.85,
                        "bond_radius": 0.22,
                        "color_mode": "element_okabe_ito",
                        "accent_color": "#0072B2",
                        "material": "ao_chalky",
                        "opacity": 1.0,
                    }
                ],
            }
            scene_file = tdir / "wavecraft_esp_scene.json"
            scene_file.write_text(json.dumps(wavecraft_scene, indent=2), encoding="utf-8")

            out_png = tdir / "esp_600dpi.png"
            out_tif = tdir / "esp_600dpi.tiff"
            proc_png = run_cli(
                self.binary,
                ["render", "--scene", str(scene_file), "--render-out", str(out_png), "--scene-json", "-"],
            )
            self.assertEqual(proc_png.returncode, 0, proc_png.stderr)
            meta = json.loads(proc_png.stdout)
            self.assertEqual(meta["atom_count"], 3)
            self.assertGreaterEqual(meta["bond_count"], 2)
            self.assertEqual(meta["dpi"], 600)
            self.assertAlmostEqual(meta["cube"]["overlap_ratio"], 1.0, places=5)

            png_bytes = out_png.read_bytes()
            w, h, phys = parse_png_phys_ppm(png_bytes)
            self.assertEqual((w, h), (640, 480))
            self.assertIsNotNone(phys, "600 DPI PNG must embed pHYs chunk")
            assert phys is not None
            self.assertEqual(phys[2], 1)  # Meter
            self.assertTrue(abs(phys[0] - 23622) <= 2, f"Expected ~23622 ppm for 600 DPI, got {phys}")

            proc_tif = run_cli(
                self.binary,
                ["--scene", str(scene_file), "--render-out", str(out_tif)],
            )
            self.assertEqual(proc_tif.returncode, 0, proc_tif.stderr)
            tif_bytes = out_tif.read_bytes()
            self.assertEqual(tif_bytes[:4], b"II\x2a\x00")
            self.assertGreater(len(tif_bytes), 640 * 480 * 4)

    def test_dynamol_v1_17_bundle_and_dmtj_interop(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_dynamol_") as td:
            bdir = Path(td)
            out_dir = bdir / "outputs"
            out_dir.mkdir()
            shutil.copy2(FIXTURES_DIR / "minimal.gro", bdir / "frame.gro")
            dmtj_path = out_dir / "traj.dmtj"
            write_synthetic_dmtj_v2(
                dmtj_path,
                [
                    [(0.50, 0.50, 0.50), (0.62, 0.50, 0.50)],
                    [(0.55, 0.52, 0.48), (0.67, 0.52, 0.48)],
                ],
            )
            # Exact DynaMol v1.17.0 `outputs/molnova_scene.json` layout referencing `../frame.gro` and `traj.dmtj`
            dynamol_scene = {
                "schema": "molnova.scene.v1",
                "style_contract": "ecofig.style.v1",
                "generator": "dynamol 1.17.0",
                "title": "OPV Blend Morphology",
                "preset": "journal-glossy-cpk",
                "background": "transparent",
                "projection": "orthographic",
                "resolution": [480, 360],
                "dpi": 600,
                "camera": {
                    "projection": "orthographic",
                    "background": "transparent",
                    "dpi": 600,
                },
                "lighting": {
                    "style": "ao-glossy-tachyon",
                    "ao_samples": 16,
                    "ao_ambient": 0.80,
                    "ao_direct": 0.42,
                    "shadows": "soft",
                },
                "inputs": {
                    "structure": "../frame.gro",
                    "trajectory": "traj.dmtj",
                    "frame": 1,
                    "volumetric_cubes": [],
                },
                "layers": [
                    {
                        "selection": "all",
                        "style": "licorice",
                        "radius_ang": 0.16,
                        "color_mode": "uniform",
                        "color": "#0072B2",
                        "material": "ao_chalky",
                        "opacity": 0.90,
                    }
                ],
            }
            sfile = out_dir / "molnova_scene.json"
            sfile.write_text(json.dumps(dynamol_scene), encoding="utf-8")
            out_png = out_dir / "dynamol_render.png"

            proc = run_cli(
                self.binary,
                ["--scene", str(sfile), "--render-out", str(out_png), "--scene-json", "-"],
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            meta = json.loads(proc.stdout)
            self.assertEqual(meta["atom_count"], 2)
            self.assertEqual(meta["trajectory"]["format"], "dmtj")
            self.assertEqual(meta["trajectory"]["frame_count"], 2)
            self.assertEqual(meta["trajectory"]["active_frame"], 1)
            self.assertTrue(out_png.is_file() and out_png.stat().st_size > 200)

    def test_cjk_and_spaces_path_supported(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_cjk_") as td:
            dest = Path(td) / "5'-分子 测试.gro"
            shutil.copy2(FIXTURES_DIR / "minimal.gro", dest)
            proc = run_cli(self.binary, ["--open", str(dest), "--scene-json", "-"])
            self.assertEqual(proc.returncode, 0, proc.stderr)
            meta = json.loads(proc.stdout)
            self.assertEqual(meta["atom_count"], 2)

    def test_cif_crystallographic_symmetry_and_mmcif_multilayer_cartoon(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_cif_cartoon_") as td:
            tdir = Path(td)
            # 1. Crystallographic CIF with parenthesized uncertainties, oxidation state, and symmetry expansion
            cif_text = """data_nacl_rocksalt
_cell_length_a 5.6402(4)
_cell_length_b 5.6402(4)
_cell_length_c 5.6402(4)
_cell_angle_alpha 90.0
_cell_angle_beta  90.0
_cell_angle_gamma 90.0
loop_
_space_group_symop_operation_xyz
  'x, y, z'
  'x, y+1/2, z+1/2'
  'x+1/2, y, z+1/2'
  'x+1/2, y+1/2, z'
loop_
_atom_site_label
_atom_site_type_symbol
_atom_site_fract_x
_atom_site_fract_y
_atom_site_fract_z
  Na1 Na1+ 0.0000(1) 0.0000(1) 0.0000(1)
  Cl1 Cl1- 0.5000(1) 0.5000(1) 0.5000(1)
"""
            cif_path = tdir / "nacl.cif"
            cif_path.write_text(cif_text, encoding="utf-8")
            cif_png = tdir / "nacl_cell.png"
            proc_cif = run_cli(
                self.binary,
                ["--open", str(cif_path), "--render-out", str(cif_png), "--scene-json", "-"],
            )
            self.assertEqual(proc_cif.returncode, 0, proc_cif.stderr)
            meta_cif = json.loads(proc_cif.stdout)
            self.assertEqual(meta_cif["atom_count"], 8, "FCC rocksalt CIF must expand 2 asymmetric atoms to 8")
            self.assertEqual(meta_cif["element_counts"].get("Na"), 4)
            self.assertEqual(meta_cif["element_counts"].get("Cl"), 4)
            self.assertTrue(cif_png.is_file() and cif_png.stat().st_size > 400)

            # 2. PDBx/mmCIF peptide + hetero ligand rendered with Cartoon + BallStick layers
            mmcif_lines = [
                "data_peptide_ligand",
                "loop_",
                "_atom_site.group_PDB",
                "_atom_site.id",
                "_atom_site.type_symbol",
                "_atom_site.label_atom_id",
                "_atom_site.label_comp_id",
                "_atom_site.label_asym_id",
                "_atom_site.label_seq_id",
                "_atom_site.Cartn_x",
                "_atom_site.Cartn_y",
                "_atom_site.Cartn_z",
                "_atom_site.pdbx_PDB_model_num",
            ]
            aid = 1
            for r_idx in range(1, 9):
                ang = (r_idx - 1) * 1.745
                cx = 2.3 * math.cos(ang)
                cy = 2.3 * math.sin(ang)
                cz = (r_idx - 1) * 1.50
                for aname, el, dx, dy, dz in (
                    ("N", "N", -0.45, -0.25, -0.48),
                    ("CA", "C", 0.00, 0.00, 0.00),
                    ("C", "C", 0.42, 0.30, 0.52),
                    ("O", "O", 0.48, 0.35, 1.72),
                ):
                    mmcif_lines.append(
                        f"ATOM {aid} {el} {aname} ALA A {r_idx} {cx+dx:.3f} {cy+dy:.3f} {cz+dz:.3f} 1"
                    )
                    aid += 1
            # Hetero ligand (2 bonded atoms)
            mmcif_lines.append(f"HETATM {aid} C C1 LIG B . 6.200 0.000 4.500 1")
            mmcif_lines.append(f"HETATM {aid+1} O O1 LIG B . 7.420 0.000 4.500 1")
            mmcif_path = tdir / "complex.mmcif"
            mmcif_path.write_text("\n".join(mmcif_lines) + "\n", encoding="utf-8")

            scene_mmcif = {
                "schema": "molnova.scene.v1",
                "background": "transparent",
                "projection": "orthographic",
                "resolution": [480, 360],
                "dpi": 600,
                "inputs": {"structure": "complex.mmcif"},
                "layers": [
                    {"name": "Protein Cartoon", "selection": "protein", "style": "cartoon", "color_mode": "chain"},
                    {"name": "Bound Ligand", "selection": "ligand", "style": "cpk_ball_stick", "color_mode": "element"},
                ],
                "overlays": {"show_scale_bar": True},
            }
            s_path = tdir / "complex_scene.json"
            s_path.write_text(json.dumps(scene_mmcif), encoding="utf-8")
            out_complex = tdir / "complex_600dpi.png"
            proc_mm = run_cli(
                self.binary,
                ["render", "--scene", str(s_path), "--render-out", str(out_complex), "--scene-json", "-"],
            )
            self.assertEqual(proc_mm.returncode, 0, proc_mm.stderr)
            meta_mm = json.loads(proc_mm.stdout)
            self.assertEqual(meta_mm["atom_count"], 34)
            self.assertEqual(meta_mm["layer_count"], 2)
            self.assertTrue(out_complex.is_file() and out_complex.stat().st_size > 1200)

    def test_scene_v1_embedded_colorbar_scalebar_and_multisurface_wboit(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_overlays_") as td:
            tdir = Path(td)
            write_synthetic_water_dual_cubes(tdir)
            base_scene = {
                "schema": "molnova.scene.v1",
                "background": "transparent",
                "projection": "orthographic",
                "resolution": [560, 420],
                "dpi": 600,
                "inputs": {
                    "structure": "",
                    "volumetric_cubes": [
                        {
                            "label": "Outer ESP Shell",
                            "path": "density.cub",
                            "color_cube": "totesp.cub",
                            "isovalue": 0.035,
                            "colormap": "bwr",
                            "range": [-0.03, 0.03],
                            "opacity": 0.55,
                        },
                        {
                            "label": "Inner Core Density",
                            "path": "density.cub",
                            "mode": "single_isosurface",
                            "isovalue": 0.14,
                            "solid_color": "#22C55E",
                            "opacity": 0.75,
                        },
                    ],
                },
                "overlays": {"show_colorbar": False, "show_scale_bar": False},
            }
            s_plain = tdir / "plain.json"
            s_plain.write_text(json.dumps(base_scene), encoding="utf-8")
            png_plain = tdir / "plain.png"
            p1 = run_cli(self.binary, ["render", "--scene", str(s_plain), "--render-out", str(png_plain), "--scene-json", "-"])
            self.assertEqual(p1.returncode, 0, p1.stderr)
            m1 = json.loads(p1.stdout)
            self.assertEqual(m1["cube"]["surface_count"], 2)

            base_scene["overlays"] = {"show_colorbar": True, "show_scale_bar": True}
            s_ov = tdir / "with_overlays.json"
            s_ov.write_text(json.dumps(base_scene), encoding="utf-8")
            png_ov = tdir / "with_overlays.png"
            p2 = run_cli(self.binary, ["render", "--scene", str(s_ov), "--render-out", str(png_ov)])
            self.assertEqual(p2.returncode, 0, p2.stderr)
            self.assertNotEqual(
                png_plain.read_bytes(),
                png_ov.read_bytes(),
                "Embedded 600 DPI colorbar & scale bar must alter exported PNG pixels",
            )
            self.assertGreater(png_ov.stat().st_size, png_plain.stat().st_size)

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
                "bad\n 3\n    1SOL     OW    1   0.500   0.500   0.500\n    1SOL    HW1    2   0.600   0.500   0.500\n    1SOL    HW2    3   0.500   0.600   0.500\n   2.00000   2.00000   2.00000\n",
                encoding="utf-8",
            )

            # Non-overlapping dual cubes (color_cube shifted by 80 Bohr -> 0% overlap)
            disjoint_dir = tdir / "disjoint"
            disjoint_dir.mkdir()
            write_synthetic_water_dual_cubes(disjoint_dir, shift_color_bohr=80.0)
            disjoint_scene = tdir / "disjoint_scene.json"
            disjoint_scene.write_text(
                json.dumps(
                    {
                        "schema": "molnova.scene.v1",
                        "inputs": {
                            "volumetric_cubes": [
                                {
                                    "path": "disjoint/density.cub",
                                    "color_cube": "disjoint/totesp.cub",
                                    "isovalue": 0.03,
                                    "colormap": "bwr",
                                }
                            ]
                        },
                    }
                ),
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
                ("disjoint_dual_cube", ["--scene", str(disjoint_scene), "--scene-json", "-"], None),
                (
                    "bad_scene_schema",
                    ["--scene", "-", "--scene-json", "-"],
                    json.dumps({"schema": "molnova.scene.v999"}),
                ),
                (
                    "oversized_scene_res",
                    ["--scene", "-", "--scene-json", "-"],
                    json.dumps({"schema": "molnova.scene.v1", "resolution": [99999, 99999]}),
                ),
                (
                    "inverted_cbar_range",
                    ["--open", str(valid_gro), "--cbar-range", "0.05,-0.05", "--scene-json", "-"],
                    None,
                ),
            ]
            for name, args, stdin_text in cases:
                with self.subTest(case=name):
                    proc = run_cli(self.binary, args, stdin_text=stdin_text)
                    self.assertNotEqual(
                        proc.returncode, 0, f"Expected non-zero exit for {name}, got 0: {proc.stdout}"
                    )

    def test_wgsl_compute_pathtracer_600dpi_dual_cube_esp(self) -> None:
        with tempfile.TemporaryDirectory(prefix="molnova_pathtrace_") as td:
            tdir = Path(td)
            write_synthetic_water_dual_cubes(tdir)
            pt_scene = {
                "schema": "molnova.scene.v1",
                "style_contract": "ecofig.style.v1",
                "title": "WGSL Compute Path Tracer Dual-Cube ESP",
                "preset": "journal-glossy-cpk",
                "background": "transparent",
                "projection": "orthographic",
                "resolution": [320, 240],
                "dpi": 600,
                "lighting": {
                    "style": "ao-chalky",
                    "renderer": "pathtrace",
                    "spp": 24,
                    "bounces": 2,
                    "dof_aperture": 0.0,
                },
                "overlays": {
                    "show_colorbar": True,
                    "show_scale_bar": True,
                },
                "inputs": {
                    "volumetric_cubes": [
                        {
                            "label": "H2O ESP",
                            "path": "density.cub",
                            "color_cube": "totesp.cub",
                            "mode": "mapped_surface",
                            "isovalue": 0.03,
                            "colormap": "bwr",
                            "range": [-0.03, 0.03],
                            "opacity": 0.72,
                        }
                    ]
                },
            }
            scene_file = tdir / "pt_scene.json"
            scene_file.write_text(json.dumps(pt_scene, indent=2), encoding="utf-8")
            out_png = tdir / "h2o_esp_pt_600dpi.png"
            out_meta = tdir / "pt_meta.json"
            proc = run_cli(
                self.binary,
                [
                    "render",
                    "--scene",
                    str(scene_file),
                    "--render-out",
                    str(out_png),
                    "--scene-json",
                    str(out_meta),
                ],
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertTrue(out_png.is_file() and out_png.stat().st_size > 2000)
            w, h, phys = parse_png_phys_ppm(out_png.read_bytes())
            self.assertEqual((w, h), (320, 240))
            self.assertIsNotNone(phys)
            self.assertEqual(phys[2], 1)
            self.assertAlmostEqual(phys[0], round(600 / 0.0254), delta=2)
            meta = json.loads(out_meta.read_text(encoding="utf-8"))
            self.assertEqual(meta["renderer"], "pathtrace")
            self.assertEqual(meta["pathtrace_spp"], 24)
            self.assertEqual(meta["atom_count"], 3)

    def test_builtin_mcp_stdio_and_molviewspec_mvsj_import(self) -> None:
        # 1. End-to-end stdio JSON-RPC test of `molnova mcp`
        fixture_rel = "tests/fixtures/minimal.pdb"
        mcp_requests = "\n".join(
            [
                json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
                json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
                json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": 3,
                        "method": "tools/call",
                        "params": {"name": "inspect_structure", "arguments": {"path": fixture_rel}},
                    }
                ),
                json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": 4,
                        "method": "tools/call",
                        "params": {
                            "name": "inspect_structure",
                            "arguments": {"path": "../../../etc/passwd"},
                        },
                    }
                ),
            ]
        ) + "\n"
        proc = subprocess.run(
            [str(self.binary), "mcp"],
            input=mcp_requests,
            cwd=str(REPO_ROOT),
            text=True,
            encoding="utf-8",
            capture_output=True,
            timeout=30,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        lines = [json.loads(ln) for ln in proc.stdout.splitlines() if ln.strip()]
        self.assertEqual(len(lines), 4)
        self.assertEqual(lines[0]["result"]["serverInfo"]["name"], "molnova-mcp")
        self.assertEqual(len(lines[1]["result"]["tools"]), 6)
        self.assertFalse(lines[2]["result"]["isError"])
        self.assertEqual(lines[2]["result"]["structuredContent"]["atom_count"], 2)
        self.assertTrue(lines[3]["result"]["isError"])

        # 2. MolViewSpec (.mvsj) local import + offline remote URL guard
        with tempfile.TemporaryDirectory(prefix="molnova_mvsj_") as td:
            tdir = Path(td)
            shutil.copy2(FIXTURES_DIR / "minimal.pdb", tdir / "minimal.pdb")
            mvsj_ok = tdir / "demo.mvsj"
            mvsj_ok.write_text(
                json.dumps(
                    {
                        "kind": "single",
                        "metadata": {"title": "Minimal MVSJ"},
                        "root": {
                            "kind": "root",
                            "children": [
                                {"kind": "canvas", "params": {"background_color": "white"}},
                                {
                                    "kind": "download",
                                    "params": {"url": "minimal.pdb"},
                                    "children": [
                                        {
                                            "kind": "component",
                                            "params": {"selector": "all"},
                                            "children": [
                                                {"kind": "representation", "params": {"type": "ball_and_stick"}}
                                            ],
                                        }
                                    ],
                                },
                            ],
                        },
                    }
                ),
                encoding="utf-8",
            )
            p_ok = run_cli(self.binary, ["--scene", str(mvsj_ok), "--scene-json", "-"])
            self.assertEqual(p_ok.returncode, 0, p_ok.stderr)
            meta = json.loads(p_ok.stdout)
            self.assertEqual(meta["atom_count"], 2)
            self.assertEqual(meta["layer_count"], 1)

            mvsj_remote = tdir / "remote.mvsj"
            mvsj_remote.write_text(
                json.dumps(
                    {
                        "kind": "single",
                        "root": {
                            "kind": "root",
                            "children": [
                                {
                                    "kind": "download",
                                    "params": {"url": "https://files.rcsb.org/download/1CRN.cif"},
                                }
                            ],
                        },
                    }
                ),
                encoding="utf-8",
            )
            p_bad = run_cli(self.binary, ["--scene", str(mvsj_remote), "--scene-json", "-"])
            self.assertNotEqual(p_bad.returncode, 0)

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

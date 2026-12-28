#!/usr/bin/env python3
"""Reproducible JOSS benchmark & rendering verification script for MolNova.

Runs directly against the lightweight public-domain structures bundled in
`paper/examples/` (`1CRN.cif` Crambin mmCIF and `MgAl2O4_spinel.cif` Spinel CIF)
using `molnova` from `PATH` (or `--bin <path>`), verifying:
  1. Native mmCIF multi-layer Cartoon + Spacefill disulfide render (`1CRN.cif`)
  2. Space-group symmetry-expanded 600 DPI WGSL `@compute` BVH path-traced render
     with VESTA RGB unit cell (`MgAl2O4_spinel.cif`)
  3. Built-in fail-closed stdio MCP server (`molnova mcp --root-dir`) round-trip
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def resolve_binary(explicit: str | None) -> str:
    if explicit:
        return explicit
    found = shutil.which("molnova")
    if found:
        return found
    repo_root = Path(__file__).resolve().parent.parent
    for rel in ("target/release/molnova.exe", "target/release/molnova"):
        cand = repo_root / rel
        if cand.is_file():
            return str(cand)
    raise SystemExit(
        "molnova binary not found on PATH or in target/release/. "
        "Install via `pip install -U molnova` or build via `cargo build --release -p molnova-app --bin molnova`."
    )


def run_scene(molnova_bin: str, scene_path: Path, out_png: Path) -> tuple[float, int]:
    t0 = time.perf_counter()
    proc = subprocess.run(
        [molnova_bin, "--scene", str(scene_path), "--render-out", str(out_png)],
        capture_output=True,
        text=True,
        check=False,
    )
    elapsed = time.perf_counter() - t0
    if proc.returncode != 0 or not out_png.is_file():
        raise RuntimeError(
            f"Render failed ({proc.returncode}): {proc.stderr.strip() or proc.stdout.strip()}"
        )
    data = out_png.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise RuntimeError(f"Output is not a valid PNG: {out_png}")
    return elapsed, len(data)


def verify_mcp_inspect(molnova_bin: str, examples_dir: Path) -> dict:
    proc = subprocess.Popen(
        [molnova_bin, "mcp", "--root-dir", str(examples_dir)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
    )
    assert proc.stdin is not None and proc.stdout is not None
    reqs = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "joss-repro", "version": "1.0"},
            },
        },
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "inspect_structure", "arguments": {"path": "MgAl2O4_spinel.cif"}},
        },
        {
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "analyze_cube_esp",
                "arguments": {
                    "density_cube": "CH3Cl_density.cub",
                    "esp_cube": "CH3Cl_totesp.cub",
                    "isovalue": 0.001,
                },
            },
        },
    ]
    for r in reqs:
        proc.stdin.write(json.dumps(r) + "\n")
    proc.stdin.flush()
    proc.stdin.close()

    resps = {}
    for line in proc.stdout:
        line = line.strip()
        if line:
            obj = json.loads(line)
            resps[obj.get("id")] = obj
    rc = proc.wait(timeout=60)
    if (
        rc != 0
        or resps.get(2, {}).get("result", {}).get("isError") is not False
        or resps.get(3, {}).get("result", {}).get("isError") is not False
    ):
        raise RuntimeError(f"molnova mcp check failed (rc={rc}): {resps}")
    return {
        "structure": resps[2]["result"]["structuredContent"],
        "esp": resps[3]["result"]["structuredContent"],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Reproduce MolNova JOSS paper examples")
    parser.add_argument("--bin", dest="molnova_bin", default=None, help="Path to molnova binary")
    parser.add_argument("--out-dir", default=None, help="Directory to save rendered PNGs")
    parser.add_argument("--spp", type=int, default=64, help="Samples per pixel for WGSL path trace")
    args = parser.parse_args()

    molnova_bin = resolve_binary(args.molnova_bin)
    examples_dir = Path(__file__).resolve().parent / "examples"
    crambin = examples_dir / "1CRN.cif"
    spinel = examples_dir / "MgAl2O4_spinel.cif"
    ch3cl_dens = examples_dir / "CH3Cl_density.cub"
    ch3cl_esp = examples_dir / "CH3Cl_totesp.cub"
    if not all(p.is_file() for p in (crambin, spinel, ch3cl_dens, ch3cl_esp)):
        raise SystemExit(f"Expected bundled examples in {examples_dir}")

    ver = subprocess.check_output([molnova_bin, "--version"], text=True).strip()
    print(f"Using {ver} ({molnova_bin})")

    tmp_ctx = tempfile.TemporaryDirectory(prefix="molnova_joss_repro_") if not args.out_dir else None
    out_dir = Path(args.out_dir) if args.out_dir else Path(tmp_ctx.name)
    out_dir.mkdir(parents=True, exist_ok=True)

    try:
        # 1. Crambin (1CRN) native mmCIF Cartoon + Spacefill S
        crambin_scene = out_dir / "crambin_1crn.scene.v1.json"
        shutil.copy2(crambin, out_dir / "1CRN.cif")
        crambin_scene.write_text(
            json.dumps(
                {
                    "schema": "molnova.scene.v1",
                    "title": "Crambin 1CRN Cartoon + Disulfides",
                    "background": "white",
                    "projection": "orthographic",
                    "resolution": [1200, 900],
                    "dpi": 600,
                    "lighting": {"style": "studio-pbr", "renderer": "raster"},
                    "camera": {"rotate_xyz_deg": [12.0, 24.0, 0.0]},
                    "inputs": {"structure": "1CRN.cif"},
                    "layers": [
                        {"selection": "all", "style": "cartoon", "color_mode": "chain"},
                        {"selection": "element S", "style": "spacefill", "color_mode": "element"},
                    ],
                    "overlays": {"show_scale_bar": True},
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        t_crn, sz_crn = run_scene(molnova_bin, crambin_scene, out_dir / "crambin_1crn.png")
        print(f"[PASS] 1CRN Crambin mmCIF Cartoon+Spacefill : {t_crn:.2f} s ({sz_crn:,} bytes)")

        # 2. Spinel (MgAl2O4) CIF symmetry-expanded WGSL Path Trace
        spinel_scene = out_dir / "spinel_pathtrace.scene.v1.json"
        shutil.copy2(spinel, out_dir / "MgAl2O4_spinel.cif")
        spinel_scene.write_text(
            json.dumps(
                {
                    "schema": "molnova.scene.v1",
                    "title": "Spinel MgAl2O4 WGSL Path Trace",
                    "background": "white",
                    "projection": "orthographic",
                    "resolution": [1200, 900],
                    "dpi": 600,
                    "lighting": {
                        "style": "glossy-metallic",
                        "renderer": "pathtrace",
                        "spp": args.spp,
                        "bounces": 2,
                    },
                    "camera": {"rotate_xyz_deg": [18.0, 26.0, 0.0]},
                    "inputs": {"structure": "MgAl2O4_spinel.cif"},
                    "layers": [
                        {
                            "selection": "all",
                            "style": "cpk_ball_stick",
                            "ball_scale": 0.85,
                            "bond_radius": 0.25,
                            "color_mode": "element",
                        }
                    ],
                    "overlays": {"show_unit_cell": True, "show_scale_bar": True},
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        t_sp, sz_sp = run_scene(molnova_bin, spinel_scene, out_dir / "spinel_pathtrace.png")
        print(
            f"[PASS] MgAl2O4 Spinel CIF WGSL Path Trace ({args.spp} SPP): "
            f"{t_sp:.2f} s ({sz_sp:,} bytes)"
        )

        # 3. CH3Cl dual-Cube ESP (sigma-hole) WGSL Path Trace with embedded dual-unit colorbar
        ch3cl_scene = out_dir / "ch3cl_esp_pathtrace.scene.v1.json"
        shutil.copy2(ch3cl_dens, out_dir / "CH3Cl_density.cub")
        shutil.copy2(ch3cl_esp, out_dir / "CH3Cl_totesp.cub")
        ch3cl_scene.write_text(
            json.dumps(
                {
                    "schema": "molnova.scene.v1",
                    "title": "CH3Cl Dual-Cube ESP (sigma-hole) WGSL Path Trace",
                    "background": "white",
                    "projection": "orthographic",
                    "resolution": [1200, 900],
                    "dpi": 600,
                    "lighting": {
                        "style": "glossy-metallic",
                        "renderer": "pathtrace",
                        "spp": args.spp,
                        "bounces": 2,
                    },
                    "camera": {"rotate_xyz_deg": [15.0, 30.0, 0.0]},
                    "inputs": {
                        "volumetric_cubes": [
                            {
                                "path": "CH3Cl_density.cub",
                                "color_cube": "CH3Cl_totesp.cub",
                                "isovalue": 0.001,
                                "colormap": "bwr",
                                "range": [-0.03, 0.03],
                                "material": "edgy_glass",
                            }
                        ]
                    },
                    "overlays": {
                        "show_colorbar": True,
                        "show_scale_bar": True,
                        "colorbar_unit": "kcal/mol",
                    },
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        t_esp, sz_esp = run_scene(molnova_bin, ch3cl_scene, out_dir / "ch3cl_esp_pathtrace.png")
        print(
            f"[PASS] CH3Cl Dual-Cube ESP WGSL Path Trace ({args.spp} SPP): "
            f"{t_esp:.2f} s ({sz_esp:,} bytes)"
        )

        # 4. Built-in fail-closed stdio MCP verification (structure + Module-12 ESP descriptors)
        mcp = verify_mcp_inspect(molnova_bin, examples_dir)
        info = mcp["structure"]
        esp = mcp["esp"]
        print(
            f"[PASS] molnova mcp inspect_structure (MgAl2O4_spinel.cif): "
            f"atoms={info.get('atom_count')}"
        )
        print(
            f"[PASS] molnova mcp analyze_cube_esp (CH3Cl): "
            f"A_tot={esp.get('surface_area_ang2'):.2f} A^2, "
            f"V_s_max={esp.get('v_s_max_kcal_mol'):+.2f} kcal/mol, "
            f"V_s_min={esp.get('v_s_min_kcal_mol'):+.2f} kcal/mol, "
            f"MPI={esp.get('mpi_kcal_mol'):.2f} kcal/mol"
        )
    finally:
        if tmp_ctx is not None:
            tmp_ctx.cleanup()


if __name__ == "__main__":
    main()

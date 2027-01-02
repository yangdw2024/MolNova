<div align="center">

<img src="./docs/assets/icon.svg" width="84" height="84" alt="MolNova GPU Molecular Visualizer Icon" />

# MolNova

**A `5.90 MB` pure-Rust (`wgpu` + `egui` + `WGSL`) GPU molecular, trajectory, and volumetric desktop visualizer — zero Python, Conda, or Electron runtime, 600 DPI path tracing on any GPU.**

[![CI](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml/badge.svg)](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/yangdw2024/MolNova?color=0ea5e9&label=Release)](https://github.com/yangdw2024/MolNova/releases)
[![PyPI](https://img.shields.io/pypi/v/molnova?color=2563eb&label=PyPI)](https://pypi.org/project/molnova/)
[![npm](https://img.shields.io/npm/v/molnova?color=dc2626&label=npm)](https://www.npmjs.com/package/molnova)
[![Crates.io](https://img.shields.io/crates/v/molnova?color=d97706&label=crates.io)](https://crates.io/crates/molnova)
[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932741.svg)](https://doi.org/10.5281/zenodo.24932741)
[![License](https://img.shields.io/badge/License-MIT-10b981.svg)](./LICENSE)

<p>
  <a href="https://yangdw2024.github.io/MolNova/">Website</a> ·
  <a href="https://yangdw2024.github.io/MolNova/manual.html">Interactive Manual</a> ·
  <a href="./docs/TUTORIAL.md">User Tutorial</a> ·
  <a href="./docs/VALIDATION.md">Validation Report</a> ·
  <a href="./paper/paper.md">JOSS Draft</a> ·
  <a href="./CHANGELOG.md">Changelog</a>
</p>

<p><strong>English</strong> · <a href="./README_ZH.md">简体中文</a></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/hero-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/hero-light.svg" />
  <img src="./docs/assets/hero-light.svg" width="900" alt="MolNova Architecture: Pure Rust wgpu and WGSL Compute Core to Four Entrypoints and OPV Ecosystem Handoff" />
</picture>

</div>

> **Scientific honesty notice (`v4.3.7`)**: Secondary structure supports PDB `HELIX`/`SHEET` headers, a Kabsch–Sander DSSP solver (`assign_dssp_secondary_structure`, `is_dssp = true`), and an explicit backbone heuristic (`is_dssp = false`). Buried interface area supports deterministic Shrake–Rupley Fibonacci SASA (`is_heuristic_proxy = false`) alongside voxel-grid contact proxies (`is_heuristic_proxy = true`). The offline WGSL path tracer uses soft Beer–Lambert tinted transmittance approximation (no Snell refraction/caustics). Large `> 250k` visible instance scenes switch to explicit `PROXY_VIEW` LOD. See [`docs/VALIDATION.md`](./docs/VALIDATION.md).

---

## Install in 30 Seconds

### Python (`pip`) · Node.js (`npx`) · Rust (`cargo`)

```bash
# Recommended: auto-downloads & SHA-256 verifies the prebuilt binary
pip install -U molnova && molnova --self-test && molnova

# Zero-install instant launch via Node.js
npx molnova

# Build from source (crates.io currently at v4.3.6; GitHub tag v4.3.7 is latest)
cargo install --git https://github.com/yangdw2024/MolNova --tag v4.3.7 molnova-app
```

> **Ask your AI Agent to run MolNova via MCP**:
> ```text
> Configure `molnova mcp --root-dir <WORKDIR>` (6 fail-closed stdio JSON-RPC tools: structure inspection, OSC morphology, trajectory RMSD/Rg, dual-Cube ESP descriptors, 600 DPI rendering, and ecofig LaTeX/Word tables).
> ```

### Direct GitHub Release Binaries (`v4.3.7`)

| Platform | Archive | Size | Architecture & Notes |
| --- | --- | ---: | --- |
| **Windows x64** | [`MolNova-v4.3.7-windows-x86_64.zip`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-windows-x86_64.zip) | **5.90 MB** | Portable GUI + CLI (`DX12` / `Vulkan`), launcher `.cmd` |
| **Linux x64** | [`MolNova-v4.3.7-linux-x86_64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-linux-x86_64.tar.gz) | **7.24 MB** | `manylinux_2_28` (`GLIBC <= 2.28` HPC compatible, `Vulkan`) |
| **macOS arm64** | [`MolNova-v4.3.7-macos-arm64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-macos-arm64.tar.gz) | **5.24 MB** | Apple Silicon (`Metal`, ad-hoc signed) |
| **macOS x64** | [`MolNova-v4.3.7-macos-x86_64.tar.gz`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/MolNova-v4.3.7-macos-x86_64.tar.gz) | **5.91 MB** | Intel macOS (`Metal`, ad-hoc signed) |
| **Checksums** | [`SHA256SUMS.txt`](https://github.com/yangdw2024/MolNova/releases/download/v4.3.7/SHA256SUMS.txt) | — | Release SHA-256 verification manifest |

### First 4 Commands

```bash
# 1. Capability handshake probe (for WaveCraft / MolForge / DynaMol / GROMACS-Studio)
molnova --capabilities-json -

# 2. Preload an ecosystem molnova.scene.v1 manifest directly into the desktop GUI
molnova --scene wavecraft_esp_scene.json

# 3. 600 DPI publication render via universal WGSL @compute BVH path tracer (no RTX required)
molnova render --scene wavecraft_esp_scene.json --pathtrace --spp 64 --style ao_chalky --dpi 600 --render-out esp_pt.png

# 4. Launch the fail-closed stdio MCP server for AI agents
molnova mcp --root-dir ./outputs
```

---

## Live Demo & Verified Real GPU Renders

![MolNova Desktop Demo](docs/assets/molnova_demo.gif)

![MolNova Desktop GUI](docs/assets/gui_main_window.png)

| PM6:NFA-C OPV Blend (`321,554` atoms) | TT4F Dual-Cube ESP (WGSL Path Tracer, 64 SPP, 600 DPI) | Protein α-Helix / β-Sheet (`128` atoms) |
| :---: | :---: | :---: |
| ![OPV 321k](docs/assets/render_opv_321k.png) | ![TT4F ESP Path Trace](docs/assets/render_tt4f_esp_pathtrace.png) | ![Protein 128](docs/assets/render_protein_128.png) |

| OSC Morphology / Percolation Analysis Tab | 118-Element Periodic Table & Color Studio | NFA-C MD Snapshot (`69,110` atoms) |
| :---: | :---: | :---: |
| ![Analysis Tab](docs/assets/gui_analysis_tab.png) | ![Periodic Table](docs/assets/gui_periodic_table.png) | ![NFA-C 69k](docs/assets/render_nfa_c_69k.png) |

---

## Verified Large-System Benchmarks (vs VMD 1.9.3)

Measured on Windows 10 x64 (**AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12**) via `scripts/reproduce_benchmarks.py`. See [`docs/VALIDATION.md`](./docs/VALIDATION.md) and [`docs/qa/science_validation.md`](./docs/qa/science_validation.md).

<p align="center">
  <img src="./docs/assets/bench_vmd_comparison.svg" width="900" alt="MolNova vs VMD 1.9.3 Load Wall-Time and Peak RSS Benchmarks" />
</p>

| Real Dataset | Atoms | MolNova (`--scene-json`) | VMD 1.9.3 (`-dispdev text`) | Wall-Time Ratio | MolNova Peak RSS | VMD Peak RSS |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **PM6:NFA-C OPV Blend (PDB, 33.3 MB)** | **321,554** | **1,913.2 ms** | 3,246.9 ms | **1.70×** | **255.3 MB** | 484.6 MB (**-47.3%**) |
| **NFA-C MD Snapshot (GRO, 4.77 MB)** | **69,110** | **692.2 ms** | 2,269.6 ms | **3.28×** | **165.3 MB** | 183.5 MB (**-9.9%**) |

> **Benchmark caveat**: MolNova executes `--open <file> --scene-json <out>` (parse + bond/cell metadata without GPU upload/render), whereas VMD runs `-dispdev text -e <tcl>` (which includes Tcl interpreter & plugin initialization). Peak RSS uses 15 ms `psutil` polling. `PM6:NFA-C` is a private local file; run `python paper/reproduce_joss_examples.py` (bundled `1CRN.cif`, `MgAl2O4_spinel.cif`, `CH3Cl` dual Cubes) or `scripts/reproduce_benchmarks.py --download-public` (`1AON`, `4V5D`) for fully public reproduction.

---

## Capability Overview & Method Status

| Capability | Status | Key Features / Honest Boundaries |
| :--- | :---: | --- |
| **GPU Impostor & Multi-Layer Rendering** | `Production` | Sphere/cylinder ray-cast impostors, 7 shading styles (`AoChalky`, Soft Clay, Studio PBR, Goodsell Toon, Glossy Metallic, Rim, Flat), Post-SSAO, 2×2 SSAA, WBOIT translucency, drag-and-drop layer reordering, 4-way Undo/Redo |
| **WGSL `@compute` BVH Path Tracer** | `Production` | Zero RTX/OptiX lock-in; analytical spheres/cylinders + `CartoonMesh` ribbons + translucent ESP/IGMH/orbital meshes; soft shadows, 2-bounce GI, DoF, transparent 600 DPI PNG/TIFF + embedded `ab_glyph` colorbars/scale bars. Uses Beer–Lambert tint approximation (no Snell refraction/caustics) |
| **Trajectories, Multi-Model & Animations** | `Production` | Streaming `.xtc` with FNV-1a `.xtc.idx` sidecar cache, DynaMol `.dmtj` v1/v2, `.trr`/`.dcd`/multi-frame `.gro`, live **PBC whole/unwrap** playback, multi-model **Kabsch SVD** superimposition, pure-Rust **GIF89a** & optional `ffmpeg` **MP4** export |
| **Biomolecules & Protein Structure** | `Production` | PDB/mmCIF, `Cartoon` ribbons/arrows, PDB header annotations, **Kabsch–Sander DSSP** (`is_dssp = true`, `H > B/E > G > I` precedence) plus explicit backbone heuristic (`is_dssp = false`), incomplete backbones tagged `Unknown` |
| **Crystallography & Volumetric Surfaces** | `Production` | Native `.cif` space-group expansion, unit-cell RGB box, `rayon` parallel Marching Cubes (CUBE/OpenDX/CCP4/MRC/XSF), multi-slot `QcVolumeStudio`, Multiwfn-compatible ESP descriptors & RDG brushing; coordination polyhedra & Miller planes `(hkl)` merge into path-traced exports |
| **OSC Morphology & Physical SASA** | `Production` | Conjugated-core PCA / Herman `S`, O(N) π–π dimer scanner + G16 3-SP bundle, **Shrake–Rupley Fibonacci SASA** (`is_heuristic_proxy = false`) with minimum-image PBC, plus voxel contact proxy (`is_heuristic_proxy = true`), noncovalent H/X/chalcogen bonds |
| **Agent / Automation / Formats** | `Production` | Built-in `molnova mcp` (6 fail-closed stdio JSON-RPC tools), `molnova.scene.v1`, offline `MolViewSpec` (`.mvsj`), bounded safe VMD-Tcl (`for`/`foreach`/`if`/`expr`), **17** text/vector/scene exports + PNG/TIFF/PathTrace + GIF/MP4 + offline CSP 3D HTML |
| **Interactive Explorer Sandbox** | `Preview` | First-person `Shift+F` exploration with `HEURISTIC_TOY_PHYSICS` preview (not thermodynamic MD); optional `--features gamepad` (off by default) |

---

## Engineering & Repository Metrics

| Metric | Verified Value | Details |
| :--- | ---: | --- |
| **Codebase** | **`96,133` Rust LOC** | `196` `.rs` files across `8` workspace crates (`molnova-app`, `render`, `science`, `compat`, `core`, `io`, `bench`, `molnova`) |
| **Git Hygiene** | **`430` tracked files** | Down from `1,209` after retiring `evidence/` & `state/` logs |
| **Test Suite** | **`512` `#[test]` attrs** | `363` unit tests in `crates/` + `149` integration/E2E tests in `tests/` (`25` consolidated `[[test]]` targets) |
| **Safety Baseline** | **`0` prod `.unwrap()`** | Multi-encoding decoding (`UTF-16`/`UTF-8`/`GBK`), bounded reads, singular unit-cell rejection, `3-OS CI` (Windows WARP / Linux Lavapipe / macOS Metal) |

---

## OPV 8-Repo Scientific Ecosystem

MolNova is the native GPU 600 DPI visualization and trajectory hub inside the connected organic photovoltaics (OPV/OSC) open-source ecosystem (`5/5` upstream repos wired to `molnova.scene.v1`):

- **[MolForge](https://github.com/yangdw2024/MolForge)** — 2D/3D structure preparation & job orchestration frontend
- **[CalChem](https://github.com/yangdw2024/CalChem)** — Pure-Rust + dynamic-CUDA electronic structure solver
- **[WaveCraft](https://github.com/yangdw2024/WaveCraft)** & **Multiwfn** — Wavefunction analysis, dual-Cube ESP/IGMH & live `molnova mcp` 600 DPI bridge
- **[DynaMol](https://github.com/yangdw2024/DynaMol)** & **[DynaMol-Studio](https://github.com/yangdw2024/DynaMol-Studio)** — GPU MD engines emitting `.dmtj` v1/v2 trajectories & `molnova.scene.v1`
- **[GROMACS-GUI](https://github.com/yangdw2024/GROMACS-GUI)** — PySide6 GROMACS workflow workbench
- **MolNova** (this repo) — Pure-Rust GPU desktop visualizer, headless 600 DPI path tracer & MCP rendering server

---

## Governance, Citation & License

- **Portal & Policies**: [Website](https://yangdw2024.github.io/MolNova/) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Validation](docs/VALIDATION.md) · [Third-Party Licenses](docs/THIRD_PARTY.md)
- **License**: [MIT License](./LICENSE) · Machine-readable metadata in [`CITATION.cff`](./CITATION.cff).

```bibtex
@software{yang2026molnova,
  author    = {Yang, Dewu},
  title     = {MolNova: Pure-Rust GPU Molecular, Trajectory, and Volumetric Visualizer},
  version   = {4.3.7},
  year      = {2026},
  publisher = {Zenodo},
  doi       = {10.5281/zenodo.24932741},
  url       = {https://doi.org/10.5281/zenodo.24932741}
}
```

# MolNova

[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.24932741.svg)](https://doi.org/10.5281/zenodo.24932741)
[![Release](https://img.shields.io/github/v/release/yangdw2024/MolNova?style=flat-square&color=2563eb&label=Release)](https://github.com/yangdw2024/MolNova/releases) [![CI](https://img.shields.io/github/actions/workflow/status/yangdw2024/MolNova/ci.yml?branch=master&style=flat-square&logo=githubactions&logoColor=white&label=CI)](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml) [![Website](https://img.shields.io/badge/Website-Live_Portal-2563eb?style=flat-square&logo=githubpages&logoColor=white)](https://yangdw2024.github.io/MolNova/) [![License](https://img.shields.io/github/license/yangdw2024/MolNova?style=flat-square)](LICENSE) [![Platform](https://img.shields.io/badge/platform-Windows_%7C_macOS_%7C_Linux-475569?style=flat-square)](https://yangdw2024.github.io/MolNova/)

[中文说明 (README_ZH.md)](README_ZH.md) · [User Manual (TUTORIAL.md)](docs/TUTORIAL.md) · [Offline HTML Manual](docs/manual.html) · [Validation Report](docs/VALIDATION.md) · [Docs Index](docs/README.md)

![MolNova Demo](docs/assets/molnova_demo.gif)

![MolNova v4.3.5 Desktop GUI](docs/assets/gui_main_window.png)

| OSC Morphology / Percolation Analysis Tab (`1600×960`) | 118-Element Periodic Table & Color Studio (`1600×960`) |
| :---: | :---: |
| ![MolNova Analysis Tab](docs/assets/gui_analysis_tab.png) | ![MolNova Periodic Table](docs/assets/gui_periodic_table.png) |

**MolNova** is a pure native Rust (`wgpu` + `egui` + `winit`) GPU-accelerated molecular, trajectory, and volumetric desktop visualizer with zero Python, Conda, or Electron runtime dependencies.

It serves as the high-performance native rendering and large-trajectory visualization core alongside complementary computational chemistry tools (`MolForge` for AI-assisted structure prep, `CalChem` for QC calculation, `WaveCraft` for Multiwfn wavefunction workflows, and `GROMACS-GUI` for MD execution).

## Highlights

- **Publication-Grade GPU Visualization**:
  - Ray-cast sphere & cylinder impostors with 360° gimbal-lock-free quaternion trackball navigation, exact 3D axis rotation HUD, dynamic near/far clipping, and Perspective / Orthographic projection.
  - **VMD-Style Multi-Layer Representations & Per-Layer Opacity**: stack independent selection layers (`all`, `protein`, `ligand`, `water`, `not element H`, `element F Cl`, `resname DON`, etc.) across Ball & Stick, Licorice, Hyperball, Spacefill VdW, Wireframe, Points, Protein `Cartoon` ribbons, and 3D Unit Cell Box overlays, with `rayon`-parallel O(N) 3D spatial-hash bond completion (`< 25 ms` on 321k atoms).
  - **7 Real-Time GPU Shading Styles + Universal WGSL `@compute` BVH Offline Path Tracer**: ChimeraX/PyMOL Soft Clay, VMD Tachyon `AoChalky`, Studio PBR, Publication Goodsell/Toon with analytical ink outlines, Glossy Metallic, Rim Glow, and Flat Technical; Post-SSAO pass ordering, 2×2 linear premultiplied SSAA, and McGuire–Bavoil **Weighted Blended OIT (WBOIT)** for overlapping multi-lobe orbitals and nested ESP/IGMH shells; plus an offline pure-WGSL `@compute` analytical BVH path tracer (`--pathtrace --spp 64`) delivering soft cast shadows, 2-bounce diffuse GI, thin-lens DoF, and zero-fringe transparent 600 DPI PNG/TIFF exports with embedded `ab_glyph` colorbars & scale bars.
  - **Native Crystallography & Biomolecular Format Support**: PDB, GRO, native `.cif` (space-group symmetry expansion) / `PDBx/mmCIF`, XYZ/ExtXYZ, MOL/SDF, MOL2, PQR, VASP POSCAR, Gaussian Cube, plus streaming `.xtc` and DynaMol `.dmtj` v1/v2 trajectories.
  - **Full 118-Element Interactive Periodic Table & 5 Global UI Themes / Font Schemes**: customize per-element RGB colors, vdW radii, colormaps, canvas/box colors, and crisp pixel-aligned typography in Light or Dark mode.
  - **Interactive VMD-Tcl Console (`for`/`foreach`/`if`/`expr`), `MolViewSpec` (`.mvsj`) Import & Built-in `molnova mcp` Server**: run bounded-safe VMD `.tcl` scripts, import offline PDBe/Mol* `.mvsj` declarative scenes, or connect AI agents directly to `molnova mcp` (6 fail-closed stdio JSON-RPC tools: structure inspection, OSC morphology, trajectory RMSD/Rg, dual-Cube ESP, 600 DPI rendering, and `ecofig` LaTeX/Word tables).
  - **Unified 16-Format Export Center**: PNG / lossless 300–600 DPI TIFF / vector SVG, PDB / GRO / XYZ / ExtXYZ / MOL V2000 / Gaussian `.gjf` / ORCA `.inp`, Wavefront OBJ / STL 3D meshes, Excel CSV / JSON / LaTeX / Markdown tables, and reproducible `.tcl` scene scripts.
- **6-Tab Scientific Analysis Studio (`molnova-science`)**:
  - **OSC Morphology & Stacking**: Conjugated-core PCA plane normals, Face-on/Edge-on histograms & Herman $S$, O(N) D–A/D–D/A–A dimer scanner with $d_{\pi}$ & lateral slip, 3D voxel domain size & Z-percolation, and batch Gaussian 16 3-SP coupling bundle export.
  - **MD Trajectory & Structure**: Kabsch RMSD, streaming Welford RMSF, mass-weighted $R_g(t)$, PBC-unwrapped $\text{MSD}(t)$ + Einstein $D$, 1D axial density $\rho(z)$, O(N) RDF $g(r)$ + running $N(r)$, and H-bond / Halogen-bond (`C–X···Y`) / Chalcogen-lock (`S···O/F/N`) detection.
  - **Volumetric & Wavefunction (Multiwfn-Compatible)**: `rayon`-parallel Gaussian CUBE / OpenDX / CCP4 / XSF Marching Cubes isosurfaces, multi-slot `QcVolumeStudio` (`#1..#4`), Multiwfn Module-12 ESP surface descriptors ($A_{\text{tot}}, V_{s,\max}, V_{s,\min}, \sigma^2_{\text{tot}}, \nu, \Pi, \text{MPI}$), interactive 2D RDG scatter brushing, and `ecofig.style.v1` ACS/Nature publication SVG & three-line LaTeX/Word table exports.

## Real Large-System Benchmark (MolNova v4.2 vs VMD 1.9.3)

Measured on Windows 10 x64 (**AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12**) via `scripts/reproduce_benchmarks.py` (see [docs/qa/science_validation.md](docs/qa/science_validation.md) and [docs/qa/osc_reproducibility.md](docs/qa/osc_reproducibility.md)):

| Real Dataset | Atoms | MolNova v4.2 Load | VMD 1.9.3 (`-dispdev text`) | Speedup | MolNova Peak RSS | VMD Peak RSS |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **PM6:NFA-C OPV Blend (PDB, 33.3 MB)** | **321,554** | **1,913.2 ms** | 3,246.9 ms | **1.70×** | **255.3 MB** | 484.6 MB (**-47.3%**) |
| **NFA-C MD Snapshot (GRO, 4.77 MB)** | **69,110** | **692.2 ms** | 2,269.6 ms | **3.28×** | **165.3 MB** | 183.5 MB (**-9.9%**) |

### Verified Real GPU Renders (`1920×1080`)

| PM6:NFA-C OPV Blend (`321,554` atoms) | TT4F Dual-Cube ESP (WGSL Path Tracer, 64 SPP, 600 DPI) | Protein α-Helix / β-Sheet (`128` atoms) |
| :---: | :---: | :---: |
| ![OPV 321k](docs/assets/render_opv_321k.png) | ![TT4F ESP Path Trace](docs/assets/render_tt4f_esp_pathtrace.png) | ![Protein 128](docs/assets/render_protein_128.png) |

## Quick Start

### Install or Launch

```bash
# Prebuilt binaries (Windows x64 / Linux x86_64 GLIBC<=2.28 / macOS arm64 & x86_64)
# Download from https://github.com/yangdw2024/MolNova/releases/tag/v4.3.5

# Rust / crates.io
cargo install molnova-app   # installs 'molnova' desktop binary (facade crate: molnova)

# Python / PyPI launcher
pip install molnova && molnova

# Node.js / npm launcher
npx molnova
```

### Build from Source

```bash
cargo build --release -p molnova-app --bin molnova
cargo test -p molnova-core -p molnova-io -p molnova-science -p molnova-compat --lib
```

### Ecosystem Scene Contract (`molnova.scene.v1`), GUI Preload & 600 DPI Headless CLI

```bash
# 1. Capability handshake probe (for WaveCraft / MolForge / GROMACS-Studio / DynaMol)
molnova --capabilities-json -

# 2. Interactive GUI preload directly from a cross-repo molnova.scene.v1 manifest (zero manual file dialogs)
molnova --scene wavecraft_esp_scene.json

# 3. Publication 600 DPI headless batch render (SSAA raster or WGSL @compute BVH path tracer)
molnova render --scene outputs/molnova_scene.json --render-out fig_morphology.png --dpi 600
molnova render --scene wavecraft_esp_scene.json --pathtrace --spp 64 --style ao_chalky --dpi 600 --render-out esp_pt.png

# 4. Built-in fail-closed stdio MCP server (for Claude Desktop / Antigravity / Codex)
molnova mcp

# 5. Direct dual-Cube ESP / IGMH CLI, MolViewSpec (.mvsj) & DynaMol .dmtj v1/v2 trajectory render
molnova render --scene crambin_view.mvsj --render-out crambin.png --dpi 600
molnova --open blend.gro --traj evap.dmtj --frame 42 --cube density.cub --color-cube totesp.cub \
        --iso 0.001 --cmap bwr --cbar-range -0.03,0.03 --transparent --dpi 600 --render-out esp.png
```

## Honest Performance & Method Boundaries

- **Hardware & CI coverage**: Physical Windows 10 + NVIDIA RTX 5060 Ti (DX12/Vulkan) verified; GitHub Actions CI covers 3 operating systems — `ubuntu-latest` (Mesa Lavapipe software Vulkan), `windows-latest` (D3D12 WARP), and `macos-latest` (Apple Metal) — plus manylinux_2_28 (`GLIBC <= 2.28`) HPC release binaries. See [docs/qa/windows_matrix.md](docs/qa/windows_matrix.md).
- **Benchmark caveat**: In `scripts/reproduce_benchmarks.py`, MolNova runs `--open --scene-json` (parse + metadata without GPU upload/render) while VMD runs `-dispdev text -e` (including Tcl runtime startup), and RSS uses 15 ms `psutil` polling. Use `--download-public` (`1AON`, `4V5D`) or `paper/reproduce_joss_examples.py` for fully public reproduction.
- **Large-scale LOD disclosure**: Interactive 10M/100M scenes use tiled `.mnov` streaming and proxy LOD (`> 250k` visible instance budget triggers the explicit `PROXY_VIEW` indicator); proxy LOD is **not** full-precision per-atom rendering of 100M spheres simultaneously.
- **Scientific approximations**: Secondary structure uses PDB headers or an explicit backbone heuristic (`is_dssp = false`); OSC interface contact area is explicitly marked `is_heuristic_proxy = true`. See [docs/qa/science_validation.md](docs/qa/science_validation.md) for tolerances and oracle details.

## License

MIT License — see [LICENSE](LICENSE).

---

## Governance & Resources

- **Interactive Website**: [https://yangdw2024.github.io/MolNova/](https://yangdw2024.github.io/MolNova/)
- **Trust & Policies**: [Security Policy](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Changelog](CHANGELOG.md)

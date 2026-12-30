---
title: 'MolNova: A Native Rust GPU-Accelerated Molecular, Trajectory, and Volumetric Visualizer with Universal WGSL Path Tracing and Quantitative Organic-Semiconductor Analysis'
tags:
  - Rust
  - computational chemistry
  - molecular visualization
  - organic photovoltaics
  - WebGPU
  - path tracing
  - molecular dynamics
authors:
  - name: Dewu Yang
    orcid: 0009-0006-6247-4924
    corresponding: true
    affiliation: 1
affiliations:
  - name: Independent Computational Chemistry & Materials Simulation Researcher
    index: 1
date: 28 December 2026
bibliography: paper.bib
---

# Summary

**MolNova** is an open-source, cross-platform desktop and headless CLI molecular visualizer written entirely in native Rust using `wgpu` (WebGPU/WGSL), `egui`, and `winit`. Unlike legacy visualization platforms that rely on OpenGL 2.x/3.x pipelines, embedded Python/Conda runtimes, or vendor-locked NVIDIA OptiX ray tracing, MolNova ships as a single zero-dependency native binary across Windows (DX12/Vulkan), Linux (`GLIBC <= 2.28` Vulkan/Lavapipe), and macOS (Apple Metal). Beyond interactive multi-layer 3D rendering of biomolecular (`PDB`, `PDBx/mmCIF`), crystallographic (`CIF` with space-group symmetry expansion, `POSCAR`), molecular dynamics (`GRO`, `XTC`, `DMTJ`), and quantum-chemical volumetric (`Gaussian Cube`, `OpenDX`, `CCP4`, `XSF`) datasets, MolNova integrates:

1. **Universal WGSL `@compute` Analytical BVH Path Tracing**: A hardware-agnostic WebGPU compute path tracer delivering soft studio softbox lighting, cast shadows, multi-bounce diffuse global illumination, dual-lobe ceramic clearcoat, thin-lens depth of field, and straight-alpha 600 DPI publication renders without requiring proprietary RTX/OptiX hardware.
2. **Real-Time Order-Independent Translucency & 600 DPI Publication Overlays**: Weighted Blended OIT (WBOIT) [@mcguire2013wboit], 2×2 linear premultiplied SSAA, Post-SSAO pass ordering, VMD Tachyon-compatible `AoChalky` shading, Taubin volume-preserving isosurface smoothing [@taubin1995signal], and embedded `ab_glyph` dual-unit colorbars (`kcal/mol` and `eV`) with world-space scale bars.
3. **Quantitative Organic-Semiconductor (OSC) & Wavefunction Analysis (`molnova-science`)**: Multi-threaded conjugated-core PCA orientation (Herman's $S$, face-on/edge-on distributions), $O(N)$ spatial-hash $\pi$–$\pi$ dimer scanning, 3D voxel domain-size and Z-percolation analysis, Kabsch RMSD [@kabsch1976solution] / streaming Welford RMSF, non-covalent interaction detection (H-bonds, halogen bonds, chalcogen locks), and Multiwfn Module-12 electrostatic potential (ESP) surface descriptors.
4. **Declarative Interoperability & AI-Agent Automation**: Support for `molnova.scene.v1` cross-repository scene manifests, read-only `MolViewSpec` (`.mvsj`) import [@midlik2025molviewspec], safe bounded VMD-Tcl scripting (`for`/`foreach`/`if`/`expr`), and a built-in fail-closed stdio Model Context Protocol server (`molnova mcp --root-dir <DIR>`).

# Statement of Need

Computational chemists and materials scientists routinely bridge three disparate software ecosystems: molecular dynamics engines such as GROMACS [@abraham2015gromacs], quantum-chemical wavefunction analyzers such as Multiwfn [@lu2012multiwfn; @lu2024multiwfn], and visualization packages such as VMD [@humphrey1996vmd], UCSF ChimeraX [@meng2023chimerax], PyMOL [@schrodinger2015pymol], OVITO [@stukowski2010ovito], VESTA [@momma2011vesta], and browser-based Mol\* [@sehnal2021molstar]. Producing reproducible, 600 DPI publication figures for organic photovoltaic (OPV) bulk heterojunctions, non-fullerene acceptor (NFA) electrostatic potential surfaces, or protein–ligand complexes currently requires fragile glue scripts across Tcl, Python, and external ray tracers (Tachyon/OptiX/Blender), frequently suffering from:

- **Deployment and GPU fragility**: Embedded Python/Conda environments and legacy OpenGL drivers break on headless Linux HPC clusters (`GLIBC 2.28`) and Apple Silicon laptops, while hardware ray-tracing paths (OptiX) exclude AMD, Intel, and Apple Metal GPUs.
- **Volumetric translucency artifacts**: Single-pass alpha blending causes back-face sorting errors and dark edge halos on overlapping dual-lobe orbitals (`HOMO`/`LUMO`) and nested ESP/IGMH isosurfaces.
- **Lack of native organic-semiconductor morphology workflows**: Existing biomolecular viewers do not natively compute conjugated-core Herman's orientation parameters, $O(N)$ donor–acceptor $\pi$–$\pi$ slip/distance matrices, 3D domain percolation, or Multiwfn-compatible ESP descriptors within the same GPU-coupled workspace.

## State of the Field

Existing tools excel in specialized domains but leave a clear integration gap: VMD [@humphrey1996vmd] and ChimeraX [@meng2023chimerax] provide mature biomolecular and Tachyon/ray-tracing workflows but depend on OpenGL/Python runtimes and vendor-specific OptiX acceleration; OVITO [@stukowski2010ovito] and VESTA [@momma2011vesta] target materials and crystallography rather than dual-Cube quantum-chemical ESP/IGMH surfaces; and Mol\* [@sehnal2021molstar] focuses on web-native biomolecular delivery rather than offline 600 DPI headless HPC rendering or large-scale OPV morphology analytics. MolNova complements these tools by unifying modern WebGPU rendering, universal WGSL compute path tracing, `rayon`-parallel scientific kernels, and fail-closed MCP automation in a single zero-runtime-dependency Rust workspace.

# Architecture and Key Capabilities

MolNova is organized into six core workspace crates (`molnova-core`, `molnova-io`, `molnova-render`, `molnova-science`, `molnova-compat`, and `molnova-app`) plus the `molnova` umbrella crate and `molnova-bench` harness, with zero production `.unwrap()` calls across all `src/` modules and strict fail-closed IO/security boundaries:

- **Ray-Cast Impostors & WBOIT/SSAA Pipeline (`molnova-render`)**: Atoms and bonds render via analytical screen-space ray-cast sphere and cylinder impostors across seven real-time shading styles (`StudioPbr`, `SoftClay`, `AoChalky`, `PublicationToon`, `GlossyMetallic`, `RimGlow`, `FlatTechnical`). Offscreen publication exports execute opaque geometry and 16-sample SSAO first, followed by WBOIT [@mcguire2013wboit] (`Rgba16Float` accumulation + `Rgba8Unorm` revealage) for translucent volumetric surfaces and 2×2 linear premultiplied downsampling.
- **Pure WGSL `@compute` Analytical BVH Path Tracer (`pathtracer.rs`, `pathtrace.wgsl`)**: Builds a compact 32-byte flat binary BVH in parallel via `rayon` over analytical spheres, dual-colored cylinders, VESTA-style RGB unit-cell frames, and Möller–Trumbore volumetric triangles with smooth barycentric Phong normal/color interpolation, tinted translucent shadow transmittance, and non-milky VMD `EdgyGlass` Fresnel transmission (visual approximation without Snell refraction or caustics). Chunked 8-SPP compute dispatches prevent Windows TDR timeouts at 4K/600 DPI while preserving exact straight-alpha transparency.
- **Parallel Volumetric & Bond Kernels (`rayon`)**: Marching Cubes isosurface extraction (`volume.rs`) parallelizes across spatial chunks and X-slabs, applies volume-preserving Taubin smoothing [@taubin1995signal] with post-smooth scalar resampling, and enforces VRAM budget guards. Covalent bond inference (`bond_infer.rs`) uses a parallel 3D spatial-hash grid with periodic boundary condition (PBC) wrapping verified against brute-force reference oracles.
- **Interoperability & MCP Automation (`scene_contract.rs`, `molviewspec.rs`, `mcp.rs`, `vmd_tcl.rs`)**: Supports declarative `molnova.scene.v1` JSON manifests, read-only `MolViewSpec` (`.mvsj`) state trees [@midlik2025molviewspec] (offline-enforced), bounded safe VMD-Tcl control flow (`for`/`foreach`/`if`/`expr` with hard step caps), `ecofig.style.v1` ACS/Nature SVG and LaTeX/Word table exports, and a 6-tool fail-closed stdio MCP server (`molnova mcp --root-dir <DIR>`) enabling direct 600 DPI handoff from external wavefunction workspaces and AI agents.

![MolNova v4.3.6 universal WGSL compute BVH path-traced render (64 SPP, 2-bounce diffuse GI, 600 DPI, 0.90 s on RTX 5060 Ti) of an authentic 188-atom non-fullerene acceptor (TT4F) dual-Cube electrostatic potential surface (179 × 123 × 80 voxels, $\rho = 0.001$ a.u.) with Taubin-smoothed `EdgyGlass` translucency, embedded dual-unit colorbar, and world-space scale bar.](fig1_pathtrace_esp.png){#fig:esp_pathtrace width="95%"}

# Verification and Benchmarks

MolNova enforces strict scientific honesty (`unit tests pass != scientific correctness`). All quantitative kernels are cross-checked against analytical oracles and external software (`MDAnalysis` [@gowers2016mdanalysis] / `libxdrfile` XTC bitstreams within $\le 0.002\text{ \AA}$, Multiwfn Module-12 ESP definitions [@lu2012multiwfn], and live GROMACS 2026.3 VMD-IMD v2 streaming). Secondary structure uses PDB `HELIX`/`SHEET` headers when present or Kabsch–Sander DSSP (`is_dssp = true`, precedence `H > B/E > G > I`, incomplete backbones marked `Unknown`), and buried OSC interface areas use deterministic Shrake–Rupley Fibonacci SASA (`is_heuristic_proxy = false`) with minimum-image PBC handling. Approximate or preview-only features—such as the Explorer toy relaxation sandbox (`HEURISTIC_TOY_PHYSICS`) and large-scale `PROXY_VIEW` LOD—remain explicitly tagged in API responses and documentation.

As shown in \autoref{fig:esp_pathtrace} and Table 1, real-world benchmarks across four canonical systems were measured on Windows 10 x64 (AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12). Note that in `scripts/reproduce_benchmarks.py`, MolNova runs `--open --scene-json` (parse and metadata without GPU upload/render) while VMD 1.9.3 runs `-dispdev text -e` (including Tcl runtime startup), and RSS is sampled via 15 ms polling. Reviewers can reproduce the public-domain crystallographic (`MgAl2O4`), biomolecular (`1CRN` [@teeter1984crambin]), dual-Cube electrostatic potential (`CH3Cl` $\sigma$-hole ESP), and `molnova mcp` workflows completely offline from the repository via `python paper/reproduce_joss_examples.py`:

| Canonical System | Format & Scale | Task | MolNova Result | Reference / Notes |
| :--- | :--- | :--- | :--- | :--- |
| **PM6:NFA-C OPV Blend** | PDB (`321,554` atoms, `33.3 MB`) | Headless parse + RSS | **1.91 s** / **255.3 MB** | VMD 1.9.3 (`-dispdev text`): `3.25 s` / `484.6 MB` (**1.70× ratio**, **-47.3% RSS**) |
| **PM6:NFA-C OPV Blend** | PDB (`321,554` atoms) | OSC PCA + Dimer + Domain | **57.8 ms** | Herman $S$, $d_{\text{dom}}$, $O(N)$ dimers |
| **TT4F NFA Dual-Cube ESP** | Dual `.cub` (`188` atoms, `179×123×80`) | WGSL Path Trace (64 SPP, 600 DPI `pHYs`) | **0.90 s** (`1280×860`) | Embedded `kcal/mol` & `eV` colorbar + scale bar |
| **Crambin (`1CRN`)** | PDBx/mmCIF (`327` atoms, 46 res) | Multi-layer `Cartoon` + `Spacefill` S | **0.88 s** (`1200×900`) | Native mmCIF + disulfide co-render (`paper/examples/`) |
| **Spinel ($\text{MgAl}_2\text{O}_4$)** | CIF $Fd\bar{3}m$ (`80` sym. atoms) | WGSL Path Trace (64 SPP, 600 DPI `pHYs`) | **0.98 s** (`1200×900`) | Space-group expansion + VESTA RGB cell (`paper/examples/`) |

: Real-world performance and rendering benchmarks of MolNova v4.3.6 across organic-semiconductor, quantum-chemical volumetric, biomolecular, and crystallographic systems.

Automated continuous integration validates MolNova on three operating systems (`ubuntu-latest` Mesa Lavapipe Vulkan, `windows-latest` D3D12 WARP, and `macos-latest` Apple Metal), executing workspace unit tests, `clippy -D warnings`, a 15-case scientific CLI validation matrix (including negative path-traversal and NaN/OOM cube guards), and `GLIBC <= 2.28` binary portability checks.

# Acknowledgements

The author thanks the developers of the Rust graphics and scientific computing ecosystems (`wgpu`, `egui`, `nalgebra`, `rayon`) and the open computational chemistry community (GROMACS, Multiwfn, VMD, VESTA, MDAnalysis, and MolViewSpec) whose open file formats and reference benchmarks guided MolNova's verification suite.

# References

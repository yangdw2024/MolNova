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
  - name: dw Yang
    orcid: 0009-0006-6247-4924
    affiliation: 1
affiliations:
  - name: Independent Computational Chemistry & Materials Simulation Researcher
    index: 1
date: 28 December 2026
bibliography: paper.bib
---

# Summary

**MolNova** is an open-source, cross-platform desktop and headless CLI molecular visualizer written entirely in native Rust using `wgpu` (WebGPU/WGSL), `egui`, and `winit`. Unlike legacy visualization platforms that rely on OpenGL 2.x/3.x pipelines, embedded Python/Conda runtimes, or vendor-locked NVIDIA OptiX ray tracing, MolNova ships as a single zero-dependency native binary across Windows (DX12/Vulkan), Linux (`GLIBC <= 2.28` Vulkan/Lavapipe), and macOS (Apple Metal). Beyond interactive multi-layer 3D rendering of biomolecular (`PDB`, `PDBx/mmCIF`), crystallographic (`CIF` with space-group symmetry expansion, `POSCAR`), molecular dynamics (`GRO`, `XTC`, `DMTJ`), and quantum-chemical volumetric (`Gaussian Cube`, `OpenDX`, `CCP4`, `XSF`) datasets, MolNova integrates:

1. **Universal WGSL `@compute` Analytical BVH Path Tracing**: A hardware-agnostic WebGPU compute path tracer delivering soft area-light cast shadows, multi-bounce diffuse global illumination, thin-lens depth of field, and straight-alpha transparent 600 DPI publication renders without requiring proprietary RTX/OptiX hardware.
2. **Real-Time Order-Independent Translucency & 600 DPI Publication Overlays**: McGuire–Bavoil Weighted Blended OIT (WBOIT), 2×2 linear premultiplied SSAA, Post-SSAO pass ordering, VMD Tachyon-compatible `AoChalky` shading, and embedded `ab_glyph` dual-unit colorbars (`kcal/mol | eV`) and world-space scale bars.
3. **Quantitative Organic-Semiconductor (OSC) & Wavefunction Analysis (`molnova-science`)**: Multi-threaded conjugated-core PCA orientation (Herman's $S$, face-on/edge-on distributions), $O(N)$ spatial-hash $\pi$–$\pi$ dimer scanning, 3D voxel domain-size and Z-percolation analysis, Kabsch RMSD / streaming Welford RMSF, non-covalent interaction detection (H-bonds, halogen bonds, chalcogen locks), and Multiwfn Module-12 electrostatic potential (ESP) surface descriptors.
4. **Declarative Interoperability & AI-Agent Automation**: Support for `molnova.scene.v1` cross-repository scene manifests, read-only `MolViewSpec` (`.mvsj`) import, safe bounded VMD-Tcl scripting (`for`/`foreach`/`if`/`expr`), and a built-in fail-closed stdio Model Context Protocol server (`molnova mcp`).

# Statement of Need

Computational chemists and materials scientists routinely bridge three disparate software ecosystems: molecular dynamics engines such as GROMACS [@abraham2015gromacs], quantum-chemical wavefunction analyzers such as Multiwfn [@lu2012multiwfn], and visualization packages such as VMD [@humphrey1996vmd], UCSF ChimeraX [@meng2023chimerax], PyMOL [@schrodinger2015pymol], OVITO [@stukowski2009ovito], and browser-based Mol\* [@sehnal2021molstar]. Producing reproducible, 600 DPI publication figures for organic photovoltaic (OPV) bulk heterojunctions, non-fullerene acceptor (NFA) electrostatic potential surfaces, or protein–ligand complexes currently requires fragile glue scripts across Tcl, Python, and external ray tracers (Tachyon/OptiX/Blender), frequently suffering from:

- **Deployment and GPU fragility**: Embedded Python/Conda environments and legacy OpenGL drivers break on headless Linux HPC clusters (`GLIBC 2.28`) and Apple Silicon laptops, while hardware ray-tracing paths (OptiX) exclude AMD, Intel, and Apple Metal GPUs.
- **Volumetric translucency artifacts**: Single-pass alpha blending causes back-face sorting errors and dark edge halos on overlapping dual-lobe orbitals (`HOMO`/`LUMO`) and nested ESP/IGMH isosurfaces.
- **Lack of native organic-semiconductor morphology workflows**: Existing biomolecular viewers do not natively compute conjugated-core Herman's orientation parameters, $O(N)$ donor–acceptor $\pi$–$\pi$ slip/distance matrices, 3D domain percolation, or Multiwfn-compatible ESP descriptors within the same GPU-coupled workspace.

MolNova addresses these gaps by unifying a modern WebGPU rendering engine, multi-core `rayon` parallel scientific kernels, and reproducible headless batch/MCP automation inside a memory-safe, zero-runtime-dependency Rust workspace.

# Architecture and Key Capabilities

MolNova is organized into six decoupled workspace crates (`molnova-core`, `molnova-io`, `molnova-render`, `molnova-science`, `molnova-compat`, and `molnova-app`) with zero production `.unwrap()` calls and strict fail-closed IO/security boundaries:

- **Ray-Cast Impostors & WBOIT/SSAA Pipeline (`molnova-render`)**: Atoms and bonds render via analytical screen-space ray-cast sphere and cylinder impostors across seven real-time shading styles (`StudioPbr`, `SoftClay`, `AoChalky`, `PublicationToon`, `GlossyMetallic`, `RimGlow`, `FlatTechnical`). Offscreen publication exports execute opaque geometry and 16-sample SSAO first, followed by Weighted Blended OIT (`Rgba16Float` accumulation + `Rgba8Unorm` revealage) for translucent volumetric surfaces and 2×2 linear premultiplied downsampling.
- **Pure WGSL `@compute` Analytical BVH Path Tracer (`pathtracer.rs`, `pathtrace.wgsl`)**: Builds a compact 32-byte flat binary BVH in parallel via `rayon` over analytical spheres, dual-colored cylinders, and Möller–Trumbore volumetric isosurface triangles. Chunked 8-SPP compute dispatches prevent Windows TDR timeouts at 4K/600 DPI while preserving exact straight-alpha transparency.
- **Parallel Volumetric & Bond Kernels (`rayon`)**: Marching Cubes isosurface extraction (`volume.rs`) parallelizes across spatial chunks and X-slabs with deterministic vertex ordering and VRAM budget guards. Covalent bond inference (`bond_infer.rs`) uses a parallel 3D spatial-hash grid with periodic boundary condition (PBC) wrapping verified against brute-force reference oracles.
- **Interoperability (`scene_contract.rs`, `molviewspec.rs`, `mcp.rs`, `vmd_tcl.rs`)**: Supports declarative `molnova.scene.v1` JSON manifests, read-only `MolViewSpec` (`.mvsj`) state trees [@bittrich2024molviewspec] (offline-enforced), bounded safe VMD-Tcl control flow (`for`/`foreach`/`if`/`expr` with hard step caps), `ecofig.style.v1` ACS/Nature SVG & LaTeX/Word table exports, and a 6-tool fail-closed stdio MCP server (`molnova mcp`).

![MolNova v4.3.5 universal WGSL compute BVH path-traced render (64 SPP, 2-bounce diffuse GI, 600 DPI, 0.90 s on RTX 5060 Ti) of an authentic 188-atom non-fullerene acceptor (TT4F) dual-Cube electrostatic potential surface (179 × 123 × 80 voxels, rho = 0.001 a.u.) with embedded dual-unit colorbar and world-space scale bar.](fig1_pathtrace_esp.png)

# Verification and Benchmarks

MolNova enforces strict scientific honesty (`unit tests pass != scientific correctness`). All quantitative kernels are cross-checked against analytical oracles and external software (`MDAnalysis`/`libxdrfile` XTC bitstreams within $\le 0.002\text{ \AA}$, Multiwfn Module-12 ESP definitions, and live GROMACS 2026.3 VMD-IMD v2 streaming). Approximate methods—including backbone heuristic secondary structure (`is_dssp = false`) and voxelized OSC interface contact proxies (`is_heuristic_proxy = true`)—are explicitly tagged in API responses and documentation.

Table 1 summarizes real-world benchmarks across four canonical systems measured on Windows 10 x64 (AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12):

| Canonical System | Format & Scale | Task | MolNova Result | Reference / Notes |
| :--- | :--- | :--- | :--- | :--- |
| **PM6:NFA-C OPV Blend** | PDB (`321,554` atoms, `33.3 MB`) | Full load + RSS | **1.91 s** / **255.3 MB** | VMD 1.9.3: `3.25 s` / `484.6 MB` (**1.70× faster**, **-47.3% RSS**) |
| **PM6:NFA-C OPV Blend** | PDB (`321,554` atoms) | OSC PCA + Dimer + Domain | **57.8 ms** | Herman $S$, $d_{\text{dom}}$, O(N) dimers |
| **TT4F NFA Dual-Cube ESP** | Dual `.cub` (`188` atoms, `179×123×80`) | 600 DPI WGSL Path Trace (64 SPP) | **0.90 s** (`1280×860`) | Embedded `kcal/mol | eV` colorbar + scale bar |
| **Crambin (`1CRN`)** | PDBx/mmCIF (`327` atoms, 46 res) | Multi-layer `Cartoon` + `Spacefill` S | **0.88 s** (`1200×900`) | Native mmCIF + disulfide co-render |
| **Spinel ($\text{MgAl}_2\text{O}_4$)** | CIF $Fd\bar{3}m$ (`80` sym. atoms) | 600 DPI WGSL Path Trace (64 SPP) | **0.98 s** (`1200×900`) | Space-group expansion + soft cast shadows |

Automated continuous integration validates MolNova on three operating systems (`ubuntu-latest` Mesa Lavapipe Vulkan, `windows-latest` D3D12 WARP, and `macos-15` Apple Metal), executing workspace unit tests, `clippy -D warnings`, a 15-case scientific CLI validation matrix (including negative path-traversal and NaN/OOM cube guards), and `GLIBC <= 2.28` binary portability checks.

# Acknowledgements

The author thanks the developers of the Rust graphics and scientific computing ecosystems (`wgpu`, `egui`, `nalgebra`, `rayon`) and the open computational chemistry community (GROMACS, Multiwfn, VMD, and MolViewSpec) whose open file formats and reference benchmarks guided MolNova's verification suite.

# References

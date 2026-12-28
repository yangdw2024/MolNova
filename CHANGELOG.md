# Changelog

All notable changes to **MolNova** are documented in this file.

## [v4.3.5]

- **Modular Refactoring of `molnova-app` (Every Source File `< 1,500` Lines)**:
  - Split all 8 oversized modules (`lib.rs`, `app.rs`, `state.rs`, `analysis.rs`, `analysis_studio.rs`, `export_studio.rs`, `explorer.rs`, `qc_studio.rs`) into cohesive sub-modules (`window_dialogs.rs`, `window_export.rs`, `window_tests.rs`, `ui_top_bar.rs`, `ui_sidebar.rs`, `state_presets.rs`, `analysis_compute.rs`, `analysis_studio_tabs.rs`, `export_formats.rs`, `explorer_physics.rs`, `qc_multiwfn.rs`) with 100% public API re-export compatibility. Largest file in `molnova-app` dropped from `3,174` lines to `1,316` lines.
- **Built-In Fail-Closed Stdio MCP Server (`molnova mcp`)**:
  - Added zero-dependency JSON-RPC 2.0 stdio MCP server (`crates/molnova-app/src/mcp.rs`) exposing 6 scientific & publication tools (`inspect_structure`, `analyze_osc_morphology`, `analyze_trajectory`, `analyze_cube_esp`, `render_scene_v1`, `export_table`) with strict workspace path-traversal guards.
- **Enhanced VMD-Tcl Safe Control Flow & `MolViewSpec` (`.mvsj`) Read-Only Import**:
  - Added pure-Rust bounded safe Tcl control flow (`vmd_tcl_flow.rs`: `for`, `foreach`, `if`/`elseif`/`else`, `[expr ...]`, `incr`, `animate goto`) with hard step (`10,000`) and nesting (`16`) runaway guards.
  - Added read-only PDBe/Mol* `MolViewSpec` (`.mvsj`) subset importer (`molviewspec.rs`) wired into `--scene <file.mvsj>` and `molnova mcp`, enforcing strict offline local-path security (rejecting hidden remote HTTP/HTTPS downloads).
- **JOSS Manuscript & Ecosystem Packaging Recipes**:
  - Added `paper/paper.md`, `paper/paper.bib`, and `paper/fig1_pathtrace_esp.png` grounded in verified benchmarks across 4 canonical systems (`PM6:NFA-C` 321k OPV blend, `TT4F` 188-atom dual-Cube ESP, `1CRN` Crambin mmCIF, `MgAl2O4` Spinel CIF).
  - Added `packaging/homebrew/molnova.rb` and `packaging/conda-forge/meta.yaml` recipes.

## [v4.3.4]

- **Universal WGSL `@compute` Analytical BVH Offline Path Tracer (`molnova-render::pathtracer`)**:
  - Added a pure WebGPU compute path tracer (`pathtrace.wgsl` + `pathtracer.rs`, zero vendor RTX/OptiX dependency, runs on DX12/Vulkan/Metal/Lavapipe/WARP) traversing a `rayon`-built flat 32-byte binary BVH over analytical spheres, analytical dual-colored cylinders, and Möller–Trumbore translucent volumetric isosurface triangles.
  - Supports soft area-light cast shadows, 2-bounce cosine-weighted diffuse GI/AO, optional thin-lens Depth of Field (`--dof`), R2 jitter anti-aliasing, chunked 8-SPP batch submission (Windows TDR safe), and exact straight-alpha transparent background output (`--pathtrace --spp 64 --dpi 600`), wired into `molnova.scene.v1` (`lighting.renderer = "pathtrace"`), CLI (`--pathtrace` / `--spp` / `--bounces` / `--dof`), and GUI Export Studio.
- **`ShadingStyle::AoChalky` (VMD Tachyon AOChalky Parity), 1-Click Glossy CPK+IGMH Preset & `ecofig.style.v1`**:
  - Added the 7th real-time GPU shading mode `ShadingStyle::AoChalky` across `sphere.wgsl`, `bonds.wgsl`, `vmd_tcl.rs`, and `scene_contract.rs`, plus the 1-click `"★ 顶刊 Glossy CPK + IGMH (Tachyon AO)"` preset in `SidebarTab::Style`.
  - Added `molnova_science::ecofig` (`EcoFigStyleV1`, `ACS Bold` / `Nature Minimal` presets, Okabe-Ito colorblind-safe palette, publication SVG exports, LaTeX booktabs & Word three-line HTML table generators) wired into `AnalysisStudio`.
- **Multi-Core `rayon` Parallel Marching Cubes & Spatial-Hash Bond Inference**:
  - Parallelized `extract_isosurface_chunked` (`molnova-render::volume`) across chunks and X-slabs with deterministic chunk ordering, VRAM budget enforcement, and cooperative cancellation.
  - Parallelized O(N) 3D spatial-hash bond inference (`molnova-io::bond_infer`) with full PBC wrapping parity verified against brute-force oracles.
- **Repository Hygiene & Single-Source Convergence**:
  - Pruned 82 unreferenced legacy PNG snapshots under `evidence/` (-13.18 MB, shrinking `evidence/` from 17.52 MB → 4.34 MB while keeping every `tests/e2e/final_delivery.rs` acceptance contract green).

## [v4.3.3]

- **Post-SSAO Pass Ordering, 2×2 Linear Premultiplied SSAA & Weighted Blended OIT (`molnova-render`)**:
  - Fixed offscreen rendering pass order (`SceneRenderer::render_scene_offscreen_rgba8_with_dpi`) so opaque molecular/cartoon geometry renders first, 16-sample SSAO executes strictly on opaque geometry depth, and unit-cell wireframes + translucent volumetric surfaces composite **after** SSAO without outer ESP/orbital shells occluding internal atom crevices.
  - Added automatic **2×2 Supersampling Anti-Aliasing (SSAA)** with physically linear premultiplied downsampling (`downsample_2x_rgba8_to_straight_srgb`) and straight-alpha unpremultiplication, eliminating edge stair-stepping and dark fringes on transparent-background 600 DPI PNG and TIFF figures.
  - Implemented McGuire & Bavoil **Weighted Blended Order-Independent Transparency (WBOIT)** (`Rgba16Float` accumulation + `Rgba8Unorm` multiplicative revealage + `wboit_compose.wgsl`) across both interactive 3D viewports and headless offscreen exports so overlapping dual-lobe orbitals (`HOMO`/`LUMO`) and nested multi-surface shells (`ESP` + `IGMH`/`RDG`) blend seamlessly without depth-culling rear lobes.
- **Zero-Dependency 600 DPI Embedded Publication Colorbar & Scale Bar (`publication_overlay.rs`)**:
  - Vector-rasterized dual-unit `ESP (kcal/mol | eV)` / `sign(λ₂)ρ (a.u.)` colorbars and world-space `Scale Bar (Å / nm)` directly onto headless CLI (`molnova render --scene`) and GUI Export Studio (`RenderPng` / `RenderTiff`) outputs using `egui`'s embedded TTF font bytes + `ab_glyph`.
- **Native `.cif` / `.mmcif` Parser, Multi-Layer `Cartoon` Co-Rendering & Multi-Slot `QcVolumeStudio`**:
  - Added full crystallographic `.cif` (space-group symmetry expansion, parenthesized uncertainties `5.4309(5)`, oxidation states) and biomolecular `PDBx/mmCIF` (`_atom_site.*`, multi-character chains, first-model NMR isolation, `_struct_conn` bonds) parser (`molnova-compat::cif`) wired across GUI drag-and-drop, File Open, and `molnova.scene.v1`.
  - Added `LayerDrawMode::Cartoon` (`compile_cartoon_layers_to_gpu` + `protein` / `ligand` / `water` selection keywords) so protein secondary-structure ribbons co-render in the same depth buffer with ligand `BallStick` and volumetric surfaces.
  - Upgraded `QcVolumeStudio` to multi-slot `QcVolumeSlot` management (`#1`, `#2`, `+ Slot`, `Remove`) so 2–4 `volumetric_cubes` remain independently adjustable and merge cleanly without overwriting secondary slots.
- **HPC `GLIBC <= 2.28` Linux Releases, macOS Ad-Hoc Codesigning, 3-OS GPU CI & Clean-Tree Hygiene**:
  - Added `macos-metal-check` (`macos-15` Apple Metal GPU + scientific validation matrix) alongside Linux Lavapipe Vulkan and Windows WARP D3D12 in `.github/workflows/ci.yml`.
  - Upgraded `.github/workflows/release.yml` to build `linux-x86_64` inside `quay.io/pypa/manylinux_2_28_x86_64` with automated `objdump -T` `GLIBC <= 2.28` verification for Rocky/RHEL 8 & Ubuntu 20.04+ HPC clusters, added `codesign --force --sign -` + launchers on macOS/Windows, and added idempotent `publish-pypi`, `publish-npm`, and `publish-crates` jobs.
  - Removed stale `state/resume.md` and redirected render unit-test PNG captures to `std::env::temp_dir()` by default so `cargo test` never dirties the working tree.

## [v4.3.2]

- **Native `molnova.scene.v1` Ecosystem Contract (`scene_contract.rs` & CLI)**:
  - Full zero-friction interop across **`WaveCraft`** (dual-Cube ESP / IGMH / dual-lobe orbital handoffs, including cube-only scenes that automatically extract molecular coordinates and infer bonds), **`DynaMol v1.17.0`** (`outputs/molnova_scene.json` with Okabe-Ito Donor/Acceptor layers), **`MolForge`**, and **`GROMACS-Studio`**.
  - Unlocked interactive GUI startup preloading (`molnova --scene <scene.json>` or `--open ... --traj ... --cube ... --color-cube ...`) directly populating `QcVolumeStudio`, multi-layer representations, trajectory timeline, and camera before first window reveal.
  - Added `--capabilities-json` handshake probe, `molnova render --scene ... --render-out ...` 600 DPI batch mode, and reverse `molnova.scene.v1 (.json)` export in Export Studio.
- **Native DynaMol `.dmtj` (v1 & v2) Streaming Trajectory Reader (`molnova_science::dmtj`)**:
  - Indexed random-access reader for `DMTJ` v1 (`f32` 12 B/atom) and v2 (`u16` quantized 6 B/atom) trajectories with `nm → Å` conversion, triclinic unit cells, and variable-particle solvent evaporation masking.
- **Publication Rendering & Dual-Cube Hardening (`molnova-render`)**:
  - Preserved Alpha transparency through the GPU SSAO pass (`ssao.wgsl` & `render_scene_offscreen_complete_with_dpi`) so 600 DPI transparent-background PNG/TIFF renders retain soft crevice ambient occlusion without dark background halos.
  - Embedded physical `pHYs` pixel-density chunks in exported PNGs alongside lossless 600 DPI Baseline TIFF 6.0 output.
  - Added fail-closed world-space AABB overlap validation (`verify_dual_cube_overlap >= 80%`) and multi-isosurface `CpuVolumeMesh::merge` composition.

## [v4.3.1]

- **CLI Fail-Closed Hotfix**: Unified headless `parse_cube_summary` with `molnova_io::guard::read_text_file_bounded` + `molnova_compat::cube::parse_cube`, rejecting non-finite (`NaN` / `Inf`) Gaussian Cube voxels with non-zero exit code instead of silently skipping them.
- **Verifiable Scientific Validation Suite (`tests/scientific_validation/`)**: Added stdlib-only CI-integrated scientific validation matrix covering golden PDB/GRO/Hybrid-36/protein fixtures, 4-frame XTC trajectory seeking, CJK+spaces paths, 11 negative red-team/security guards, full 11-point SemVer sync check, and optional live GROMACS built-in solvent box cross-checks (`spc216.gro`, `tip4p.gro`, `tip5p.gro`).

## [v4.3.0]

- **Stability & Safety (P0/P1)**:
  - Disabled ANSI escape codes on Windows console logs (`.with_ansi(!cfg!(windows))`).
  - Added Win32 `GetForegroundWindow()` parent binding for Windows file dialogs and zero-dependency `osascript` / `zenity` / `kdialog` fallbacks on macOS and Linux.
  - Rebuilt Multiwfn integration as an asynchronous, isolated per-run temp sandbox with `Multiwfnpath` + sibling `settings.ini` propagation, RAII `ActiveProcessGuard` cleanup, executable filename whitelist, temp-dir execution block, and 2026+ banner version warning.
  - Unified `reset_per_molecule_state()` and generation-keyed GPU/explorer/IMD/sandbox cache invalidation across every molecule switch path.
  - Fixed IMD & Toy Relaxation Sandbox frame polling accidentally nested inside the click-pick block in `lib.rs`.
  - Added zero-dependency multi-encoding decoder (`UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK`) and bounded file reader with 128 KiB head probing and OS memory headroom guard (`max(2 GiB, 20% available RAM)`).
  - Enforced `UnitCell` non-singularity (`|det(lattice)| > 1e-8`) on both PDB `CRYST1` and GRO box constructors.
  - Eliminated all production `.unwrap()` calls across all 6 core crates (`TOTAL = 0`).
- **Rendering, 2D Plots & Offline 3D Export (P2)**:
  - Upgraded `VolumeRenderPipeline` to true 2-Pass depth-prepass translucent isosurfaces (prevents back-face bleed and double-layer striping).
  - Decoupled 2D publication SVG export (`PlotExportTheme`: `AcsBold`, `NatureMinimal`, `TransparentInk`, `DarkSlide`), Okabe-Ito colorblind-safe palette, paired X/Y axis inversion, signed negative-Y preservation, and `<clipPath>` bounds.
  - Added self-contained, zero-external-URL, strict-CSP, `textContent`-only XSS-safe offline interactive 3D HTML export.
- **Persistence & Modularity (P3)**:
  - Extended `Preferences` (`preferences.json`) with backward-compatible appearance & layout persistence loaded on startup and atomically saved on close.
  - Extracted `explorer_hud.rs` from `explorer.rs` and `volumetric_analysis.rs` from `advanced_analysis.rs`.
- **Cross-Platform Release Automation & Validation (P4/P5)**:
  - Added `.github/workflows/release.yml` for 4-target prebuilt binaries (`windows-x86_64`, `linux-x86_64`, `macos-arm64`, `macos-x86_64`) + `SHA256SUMS.txt`.
  - Upgraded PyPI and npm thin launchers for 4-platform auto-download, dynamic `SHA256SUMS.txt` verification, `--self-test`, and Gatekeeper guidance.
  - Added `scripts/verify_version_sync.py` and `docs/VALIDATION.md`.

## [v4.2.1]

- Initial / latest documented release of **MolNova**: High-performance native Rust (wgpu + egui + WGSL) molecular, trajectory, and volumetric desktop visualizer.
- Deployed interactive project portal at https://yangdw2024.github.io/MolNova/
- Standardized CI verification, redlines audit compliance, and OSS governance files.

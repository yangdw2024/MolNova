# MolNova Scientific & Engineering Validation Summary (`v4.3.5`)

> **Core Principle**: `unit tests pass ≠ scientific correctness`. This document transparently records verified reference comparisons, exact safety bounds, and known limitations.

## 1. Real External Software Benchmarks

Measured on Windows 10 x64 (**AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12**) via `scripts/reproduce_benchmarks.py`:

> **Methodology Caveat**: In `scripts/reproduce_benchmarks.py`, MolNova executes `--open <file> --scene-json <out>` (file parse + bond/cell metadata without GPU upload/render), whereas VMD runs `-dispdev text -e <tcl>` (which includes Tcl interpreter & plugin initialization). Peak RSS is sampled via 15 ms `psutil` polling and may miss shorter transient spikes. `PM6:NFA-C` is a private local dataset; use `python scripts/reproduce_benchmarks.py --download-public` (`1AON`, `4V5D`) or `python paper/reproduce_joss_examples.py` for fully public reproduction.

| Real Dataset | Atoms | MolNova Load (`--scene-json`) | VMD 1.9.3 (`-dispdev text`) | Wall-Time Ratio | MolNova Peak RSS | VMD Peak RSS |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **PM6:NFA-C OPV Blend (PDB, 33.3 MB)** | 321,554 | 1,913.2 ms | 3,246.9 ms | **1.70×** | 255.3 MB | 484.6 MB (-47.3%) |
| **NFA-C MD Snapshot (GRO, 4.77 MB)** | 69,110 | 692.2 ms | 2,269.6 ms | **3.28×** | 165.3 MB | 183.5 MB (-9.9%) |

- **Live VMD-IMD v2 Protocol Check** (GROMACS 2026.3 `-imdport`, 2-water micro-system): verified handshake (`type=4, version=2, endian=<`), real-time coordinate & energy streaming (`T=331.39 K`), bounded force steering (`OW0: 5.001 → 5.105 → 5.170 Å`), and clean disconnect.

## 2. Explicit Scientific & Method Boundaries

- **Secondary Structure**: Uses PDB `HELIX`/`SHEET` headers when present; otherwise uses an explicit backbone geometric heuristic (`is_dssp = false`). Never presented as DSSP.
- **OSC Morphology & Interface Metrics**: Conjugated-core PCA / Herman `S` / π–π dimer scanning use real topology/coordinates; interface contact area proxy is explicitly marked `is_heuristic_proxy = true`.
- **Explorer Toy Relaxation Sandbox**: Explicitly labeled `HEURISTIC_TOY_PHYSICS` / `SANDBOX_MODE` — intended only for visual intuitive preview, not physical thermodynamics.
- **Large-Scale Streaming & LOD**: Scenes exceeding `250k` visible instance budget display the explicit `PROXY_VIEW` indicator; proxy LOD is **not** simultaneous full-precision rendering of 100M spheres.
- **Multiwfn Integration**: Executes inside an isolated per-run temp directory (`molnova_mwfn_<pid>_<stamp>`) with `Multiwfnpath` and sibling `settings.ini` propagation, RAII `ActiveProcessGuard` cleanup, executable filename whitelist, and banner version warning when Multiwfn `2026+` / `2027+` is detected (to prevent silent Menu 5/20 contract drift against 3.8).

## 3. Robustness, Rendering & Security Hardening (`v4.3.5`)

- **Modular Refactoring, Built-In `molnova mcp`, `MolViewSpec` (`.mvsj`) & Safe VMD-Tcl (`v4.3.5`)**: All `molnova-app` source modules refactored below `1,500` lines (`max = 1,340` lines in `vmd_tcl.rs`); fail-closed stdio JSON-RPC 2.0 MCP server (`molnova mcp --root-dir <DIR>`) verified with 6 scientific tools and path-traversal rejection; offline-enforced `MolViewSpec` (`.mvsj`) importer rejects remote HTTP/HTTPS URLs; bounded VMD-Tcl control flow (`for`/`foreach`/`if`/`expr`) enforces hard step (`10,000`) and depth (`16`) guards.
- **Universal WGSL `@compute` Analytical BVH Path Tracer (`v4.3.4`)**: Pure WebGPU compute path tracer (`pathtrace.wgsl`, zero vendor RTX/OptiX dependency) validated against analytical Ray-Sphere/Ray-Cylinder oracles and GPU transparent-background crevice shadow/GI regression tests; wired into `molnova.scene.v1` (`lighting.renderer = "pathtrace"`), CLI (`--pathtrace --spp 64 --dpi 600`), and GUI Export Studio.
- **Multi-Core `rayon` Parallel Volume & Bond Engines (`v4.3.4`)**: Parallel chunked/X-slab Marching Cubes (`molnova-render::volume`) with deterministic chunk order and VRAM budget enforcement, plus parallel 3D spatial-hash bond inference (`molnova-io::bond_infer`) verified for exact PBC parity against brute-force oracles.
- **`ShadingStyle::AoChalky`, WBOIT & 2×2 Linear Premultiplied SSAA**: 7 real-time GPU shading modes (including VMD Tachyon `AoChalky`), Post-SSAO pass ordering, McGuire–Bavoil WBOIT translucency, embedded 600 DPI `ab_glyph` colorbars/scale bars, and `ecofig.style.v1` ACS/Nature publication SVG & three-line tables.

- **Zero production `.unwrap()`**: Verified `0` production `.unwrap()` calls across `molnova-core`, `molnova-io`, `molnova-render`, `molnova-science`, `molnova-compat`, and `molnova-app`.
- **Multi-encoding & Bounded IO**: `molnova_io::encoding::decode_text_bytes` handles `UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK (native CP936 on Windows)`; `read_text_file_bounded` enforces size caps, 128 KiB head probing, and OS memory headroom reservation (`max(2 GiB, 20% available RAM)`).
- **Unit Cell Singularity Guard**: Both `UnitCell::from_pdb_cryst1` and `UnitCell::from_gro_box_nm` reject singular/degenerate boxes (`|det(lattice)| <= 1e-8` or non-finite).
- **Cross-Repo `molnova.scene.v1` & `.dmtj` Validation (`v4.3.3`)**: Verified WaveCraft dual-Cube ESP (`density.cub` + `totesp.cub`, fail-closed AABB overlap `>= 80%`) 600 DPI PNG (`pHYs` `23622 ppm`) & TIFF rendering with transparent-background SSAO, plus DynaMol `v1.17.0` `.dmtj` v2 quantized trajectory & Okabe-Ito multi-layer handoff.
- **2-Pass Translucent Isosurfaces**: `VolumeRenderPipeline` performs a depth-only prepass (`ColorWrites::empty()`, `depth_write_enabled: true`) followed by an alpha-blended shaded pass (`depth_write_enabled: false`, `LessEqual`), preventing double-layer striping and back-face bleed.
- **Decoupled 2D Publication SVG**: `PlotExportTheme` (`AcsBold`, `NatureMinimal`, `TransparentInk`, `DarkSlide`), Okabe-Ito palette, paired X/Y axis inversion, signed negative-Y preservation, and case-preserving math labels (`sign(λ₂)ρ`).
- **Offline Interactive 3D HTML Export**: Zero external URLs, strict CSP (`default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'`), `<` JSON escaping, and `textContent`-only DOM writes.
- **CI & Platform Coverage**: GitHub Actions verifies 3 operating systems — `ubuntu-latest` (Mesa Lavapipe software Vulkan), `windows-latest` (D3D12 WARP + full workspace clippy/tests + `verify_security`), and `macos-latest` (Apple Metal) — running `core`, `io`, `compat`, `science`, `render`, and `app` library suites across all three platforms. Release workflow `.github/workflows/release.yml` builds 4 targets (`windows-x86_64`, `linux-x86_64` with `GLIBC <= 2.28`, `macos-arm64`, `macos-x86_64`) with `SHA256SUMS.txt`.

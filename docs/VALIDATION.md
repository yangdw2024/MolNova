# MolNova Scientific & Engineering Validation Summary (`v4.4.0`)

> **Core Principle**: `unit tests pass ≠ scientific correctness`. This document transparently records verified reference comparisons, exact safety bounds, and known limitations.

## 1. Real External Software Benchmarks

Measured on Windows 10 x64 (**AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12**) via `scripts/reproduce_benchmarks.py`:

| Real Dataset | Atoms | MolNova Load | VMD 1.9.3 (`-dispdev text`) | Speedup | MolNova Peak RSS | VMD Peak RSS |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| **PM6:FClFCl OPV Blend (PDB, 33.3 MB)** | 321,554 | 1,913.2 ms | 3,246.9 ms | **1.70×** | 255.3 MB | 484.6 MB (-47.3%) |
| **FClFCl MD Snapshot (GRO, 4.77 MB)** | 69,110 | 692.2 ms | 2,269.6 ms | **3.28×** | 165.3 MB | 183.5 MB (-9.9%) |

- **Live VMD-IMD v2 Protocol Check** (GROMACS 2026.3 `-imdport`, 2-water micro-system): verified handshake (`type=4, version=2, endian=<`), real-time coordinate & energy streaming (`T=331.39 K`), bounded force steering (`OW0: 5.001 → 5.105 → 5.170 Å`), and clean disconnect.

## 2. Explicit Scientific & Method Boundaries

- **Secondary Structure**: Uses PDB `HELIX`/`SHEET` headers when present; otherwise uses an explicit backbone geometric heuristic (`is_dssp = false`). Never presented as DSSP.
- **OSC Morphology & Interface Metrics**: Conjugated-core PCA / Herman `S` / π–π dimer scanning use real topology/coordinates; interface contact area proxy is explicitly marked `is_heuristic_proxy = true`.
- **Explorer Toy Relaxation Sandbox**: Explicitly labeled `HEURISTIC_TOY_PHYSICS` / `SANDBOX_MODE` — intended only for visual intuitive preview, not physical thermodynamics.
- **Large-Scale Streaming & LOD**: Scenes exceeding `250k` visible instance budget display the explicit `PROXY_VIEW` indicator; proxy LOD is **not** simultaneous full-precision rendering of 100M spheres.
- **Multiwfn Integration**: Executes inside an isolated per-run temp directory (`molnova_mwfn_<pid>_<stamp>`) with `Multiwfnpath` and sibling `settings.ini` propagation, RAII `ActiveProcessGuard` cleanup, executable filename whitelist, and banner version warning when Multiwfn `2026+` / `2027+` is detected (to prevent silent Menu 5/20 contract drift against 3.8).

## 3. Robustness, Rendering & Security Hardening (`v4.4.0`)

- **Zero production `.unwrap()`**: Verified `0` production `.unwrap()` calls across `molnova-core`, `molnova-io`, `molnova-render`, `molnova-science`, `molnova-compat`, and `molnova-app`.
- **Multi-encoding & Bounded IO**: `molnova_io::encoding::decode_text_bytes` handles `UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK (native CP936 on Windows)`; `read_text_file_bounded` enforces size caps, 128 KiB head probing, and OS memory headroom reservation (`max(2 GiB, 20% available RAM)`).
- **Unit Cell Singularity Guard**: Both `UnitCell::from_pdb_cryst1` and `UnitCell::from_gro_box_nm` reject singular/degenerate boxes (`|det(lattice)| <= 1e-8` or non-finite).
- **Cross-Repo `molnova.scene.v1` & `.dmtj` Validation (`v4.4.0`)**: Verified WaveCraft dual-Cube ESP (`density.cub` + `totesp.cub`, fail-closed AABB overlap `>= 80%`) 600 DPI PNG (`pHYs` `23622 ppm`) & TIFF rendering with transparent-background SSAO, plus DynaMol `v1.17.0` `.dmtj` v2 quantized trajectory & Okabe-Ito multi-layer handoff.
- **2-Pass Translucent Isosurfaces**: `VolumeRenderPipeline` performs a depth-only prepass (`ColorWrites::empty()`, `depth_write_enabled: true`) followed by an alpha-blended shaded pass (`depth_write_enabled: false`, `LessEqual`), preventing double-layer striping and back-face bleed.
- **Decoupled 2D Publication SVG**: `PlotExportTheme` (`AcsBold`, `NatureMinimal`, `TransparentInk`, `DarkSlide`), Okabe-Ito palette, paired X/Y axis inversion, signed negative-Y preservation, and case-preserving math labels (`sign(λ₂)ρ`).
- **Offline Interactive 3D HTML Export**: Zero external URLs, strict CSP (`default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'`), `<` JSON escaping, and `textContent`-only DOM writes.
- **CI & Platform Coverage**: GitHub Actions verifies `ubuntu-latest` (Mesa Lavapipe software Vulkan) and `windows-latest` (D3D12 WARP + full workspace clippy/tests). Release workflow `.github/workflows/release.yml` builds 4 targets (`windows-x86_64`, `linux-x86_64`, `macos-arm64`, `macos-x86_64`) with `SHA256SUMS.txt`.
